//! Founder-turn spread. City order matters because conversions take effect
//! immediately, including in cities owned by another player.
use super::{benefits::player_bonus, *};
use c6_rules::Alliance;
use crate::state::City;

pub(super) fn local_pressure(
    rules: &CompiledRules,
    s: &GameState,
    city: &City,
    holy: CityId,
) -> i32 {
    let base = if city.id == holy {
        4
    } else if has_holy_site(rules, s, city.id) {
        if s.has_city_state_bonus(city.owner, c6_rules::CityState::Jerusalem) {
            4
        } else {
            2
        }
    } else {
        1
    };
    let player = player_bonus(rules, s, city.owner, Channel::PressurePercent);
    let local = city.inherited_religion.pressure_percent
        + modifiers::sum_i32(
            rules,
            s,
            TargetKind::City,
            Channel::PressurePercent,
            &EvalContext::for_city(city.owner, city.id),
        );
    let project = city
        .district_activity(rules)
        .map_or(0, |a| i32::from(a.religious_pressure_percent));
    // Only local pressure scales with speed. Trade pressure is added separately.
    s.game_speed()
        .inverse_q8(base * 256 * (100 + player + local + project) / 100)
}

pub(super) fn blocked(s: &GameState, city: &City, faith: ReligionId, founder: PlayerId) -> bool {
    if let Some(other) = city.majority_religion().filter(|&other| other != faith)
        && let Some(r) = s.religions().get(other)
        && s.diplomacy().get(founder, r.founder).alliance_kind == Some(Alliance::Religious)
    {
        return true;
    }
    !benefits::combat_pressure_allowed(s, city, faith)
}

// Each direction is a presence check. Overlapping routes with identical
// endpoints count once, and each bonus belongs to that route's origin player.
#[derive(Default, Clone, Copy)]
pub(super) struct TradePressure {
    outgoing: i32,
    returning: i32,
}

impl TradePressure {
    pub(super) fn include(&mut self, outgoing: bool, modifier: i32) {
        let (entry, base) = if outgoing {
            (&mut self.outgoing, 256)
        } else {
            (&mut self.returning, 128)
        };
        *entry = base + base * modifier / 100;
    }

    pub(super) fn total(self) -> i32 {
        self.outgoing + self.returning
    }
}

pub(super) fn route_pressure(
    rules: &CompiledRules,
    s: &GameState,
    source: CityId,
    mut visit: impl FnMut(CityId, bool, i32),
) {
    for (_, route) in s.trade_routes().iter() {
        let (target, outgoing) = if route.origin == source {
            (route.destination, true)
        } else if route.destination == source {
            (route.origin, false)
        } else {
            continue;
        };
        visit(
            target,
            outgoing,
            player_bonus(rules, s, route.owner, Channel::TradePressurePercent),
        );
    }
}

pub(super) fn radius(rules: &CompiledRules, s: &GameState, actor: PlayerId) -> u32 {
    PASSIVE_PRESSURE_RADIUS.saturating_add_signed(player_bonus(
        rules,
        s,
        actor,
        Channel::PressureRange,
    ))
}

/// The city panel uses the source owner's range and religious alliance
/// bonus. SpreadMyReligion instead uses the founder's range and bypasses
/// this panel-only multiplier. Neither query predicts subsequent conversions.
pub fn city_pressure_q8(
    rules: &CompiledRules,
    s: &GameState,
    from: CityId,
    to: CityId,
) -> Option<(ReligionId, i32)> {
    let source = s.cities().get(from)?;
    let target = s.cities().get(to)?;
    let faith = source.majority_religion()?;
    let religion = s.religions().get(faith)?;
    if from == to || blocked(s, target, faith, religion.founder) {
        return None;
    }
    let mut route = TradePressure::default();
    route_pressure(rules, s, from, |dest, outgoing, modifier| {
        if dest == to {
            route.include(outgoing, modifier);
        }
    });
    let mut amount = route.total();
    if s.board().geometry().distance(source.plot, target.plot) <= radius(rules, s, source.owner) {
        amount += local_pressure(rules, s, source, religion.holy_city);
    }
    if s.ally_at_level(source.owner, Alliance::Religious, 3)
        .and_then(|id| s.players().get(id)?.religion)
        .is_some_and(|ally_religion| target.followers(ally_religion) == 0)
    {
        amount = amount * (256 + 20 * 256 / 100) / 256;
    }
    (amount > 0).then_some((faith, amount))
}

pub fn settle_pressure(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let _ = spread(rules, w, actor, None);
}

struct Catchment {
    cities: c6_core::BitSet,
    opaque_sources: c6_core::BitSet,
}

/// Close the owner's catchment over both local and trade links *before*
/// inspecting a majority. A new convert can spread to a later city on
/// this very pass. Only the traversal order comes from city slots.
pub(crate) fn project_pressure(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
) -> Option<()> {
    let s = w.state();
    let p = s.players().get(actor)?;
    let Some(faith) = p.religion else {
        return Some(());
    };
    let range = radius(rules, s, actor) as u16;
    let mut catchment = c6_core::BitSet::new(s.cities().slot_count());
    let mut work = p.cities.clone();
    // A remote conversion can pay an owner's quest even if its
    // pressure can never reach an owned city.
    for q in s.quests().active() {
        if q.actor == actor && q.objective == crate::state::quests::Quest::ConvertCapital(faith) {
            work.push(s.players().get(q.minor)?.capital);
        }
    }
    let mut opaque_sources = c6_core::BitSet::new(s.cities().slot_count());
    while let Some(id) = work.pop() {
        let c = s.cities().get(id)?;
        if !catchment.insert(id.index()) {
            continue;
        }
        if !p.visible.contains(c.plot.index()) {
            return None;
        }
        if c.owner != actor {
            let host = s.players().get(c.owner)?;
            // The religion lens shows followers, accumulated pressure and
            // an existing source's outgoing pressure. It cannot predict
            // a third party's project or governor effects after conversion.
            // Citadel of God can block incoming pressure. Even a
            // minor with a Holy Site could be running Prayers.
            if host.kind == PlayerKind::Major && host.religion.is_some() {
                return None;
            }
            if c.majority_religion() != Some(faith)
                && (host.kind == PlayerKind::Major || has_holy_site(rules, s, id))
            {
                opaque_sources.insert(id.index());
            }
        }
        for plot in s.board().geometry().neighborhood(c.plot, range) {
            if !p.visible.contains(plot.index()) {
                return None;
            }
            if let Some((next, _)) = s.city_at_plot(plot) {
                work.push(next);
            }
        }
        // The observed city lists routes in both directions. Require
        // visibility of the remote endpoint before reading its faith.
        for (_, route) in s.trade_routes().iter() {
            if route.origin == id {
                work.push(route.destination);
            } else if route.destination == id {
                work.push(route.origin);
            }
        }
    }
    spread(
        rules,
        w,
        actor,
        Some(&Catchment {
            cities: catchment,
            opaque_sources,
        }),
    )
}

fn spread(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    projection: Option<&Catchment>,
) -> Option<()> {
    let s = w.state();
    let faith = s.players().get(actor)?.religion?;
    let religion = s.religions().get(faith)?;
    let holy = religion.holy_city;
    let range = radius(rules, s, actor);

    // Only the order is stable. Read the actual majority when visiting each city.
    let mut cities = Vec::with_capacity(s.cities().len());
    for (_, player) in s.players().iter() {
        cities.extend(
            player
                .cities_in_slot_order()
                .filter(|id| projection.is_none_or(|mask| mask.cities.contains(id.index()))),
        );
    }
    let mut trade = if s.trade_routes().is_empty() {
        Vec::new()
    } else {
        vec![TradePressure::default(); s.cities().slot_count()]
    };
    for &from in &cities {
        let s = w.state();
        let Some(source) = s.cities().get(from) else {
            continue;
        };
        if source.majority_religion() != Some(faith) {
            continue;
        }
        if projection.is_some_and(|mask| mask.opaque_sources.contains(from.index())) {
            return None;
        }
        let plot = source.plot;
        let mut base = local_pressure(rules, s, source, holy);
        let mut routes = None;
        for &to in &cities {
            if from == to {
                continue;
            }
            let s = w.state();
            let Some(target) = s.cities().get(to) else {
                continue;
            };
            let mut amount = if s.board().geometry().distance(plot, target.plot) <= range {
                base
            } else {
                0
            };
            if !trade.is_empty() {
                // Losing a patron may cancel a route between two
                // destinations of the same source.
                if Some(s.trade_routes().len()) != routes {
                    routes = Some(s.trade_routes().len());
                    trade.fill(TradePressure::default());
                    route_pressure(rules, s, from, |dest, outgoing, modifier| {
                        trade[dest.index()].include(outgoing, modifier);
                    });
                }
                amount += trade[to.index()].total();
            }
            if amount > 0 && !blocked(s, target, faith, actor) {
                let minor = s
                    .players()
                    .get(target.owner)
                    .is_some_and(|p| p.kind == PlayerKind::CityState);
                benefits::change(rules, w, to, |c| {
                    c.add_pressure_q8(faith, amount);
                    // Passive pressure invalidates the recipient even when
                    // rounding leaves every follower count unchanged.
                    c.next_religion = crate::state::NextReligion::Pending;
                });
                // An envoy earned here can grant or remove Jerusalem's
                // Holy Site multiplier before the very next destination.
                if minor {
                    let s = w.state();
                    base = local_pressure(rules, s, s.cities().get(from).unwrap(), holy);
                }
            }
        }
    }
    Some(())
}
