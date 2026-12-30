//! Founder-turn spread. City order matters because conversions take effect
//! immediately, including in cities owned by another player.
use super::{benefits::player_bonus, *};
use crate::state::City;
use c6_rules::Alliance;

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
        + Evaluation::for_city(rules, s, city.owner, city.id)
            .sum_i32(TargetKind::City, Channel::PressurePercent);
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

pub fn settle_pressure(w: &mut WorldMut<'_>, actor: PlayerId) {
    let rules = w.rules();
    let s = w.state();
    let Some(faith) = s.players().get(actor).and_then(|p| p.religion) else {
        return;
    };
    let Some(religion) = s.religions().get(faith) else {
        return;
    };
    let holy = religion.holy_city;
    let range = radius(rules, s, actor);

    // Only the order is stable. Read the actual majority when visiting each city.
    let mut cities = Vec::with_capacity(s.cities().len());
    for (_, player) in s.players().iter() {
        cities.extend(player.cities_in_slot_order());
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
                benefits::change(w, to, |c| {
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
}
