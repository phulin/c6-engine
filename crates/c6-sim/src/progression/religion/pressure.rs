//! Founder-turn spread. City order matters because conversions take effect
//! immediately, including in cities owned by another player.
use super::{benefits::player_bonus, *};
use c6_rules::Alliance;
use c6_state::City;

fn local_pressure(rules: &CompiledRules, s: &GameState, city: &City, holy: CityId) -> i32 {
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
    let local = modifiers::sum_i32(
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

fn blocked(s: &GameState, city: &City, faith: ReligionId, founder: PlayerId) -> bool {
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
struct TradePressure {
    outgoing: i32,
    returning: i32,
}

impl TradePressure {
    fn include(&mut self, outgoing: bool, modifier: i32) {
        let (entry, base) = if outgoing {
            (&mut self.outgoing, 256)
        } else {
            (&mut self.returning, 128)
        };
        *entry = base + base * modifier / 100;
    }

    fn total(self) -> i32 {
        self.outgoing + self.returning
    }
}

fn route_pressure(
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

fn radius(rules: &CompiledRules, s: &GameState, actor: PlayerId) -> u32 {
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
    spread(rules, w, actor, false);
}

/// A foreign city can start spreading partway through the pass. Neither
/// testing its current faith nor probing for an unseen source is safe.
/// Check the whole local catchment and the owner's trade endpoints first.
pub(crate) fn project_pressure(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
) -> Option<()> {
    let s = w.state();
    let p = s.players().get(actor)?;
    if p.religion.is_none() {
        return Some(());
    }
    let range = radius(rules, s, actor) as u16;
    for &id in &p.cities {
        let c = s.cities().get(id)?;
        for plot in s.board().geometry().neighborhood(c.plot, range) {
            if !p.visible.contains(plot.index())
                || s.city_at_plot(plot)
                    .is_some_and(|(_, city)| city.owner != actor)
            {
                return None;
            }
        }
    }
    for (_, route) in s.trade_routes().iter() {
        if p.cities.contains(&route.origin) != p.cities.contains(&route.destination) {
            return None;
        }
    }
    spread(rules, w, actor, true);
    Some(())
}

fn spread(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, domestic: bool) {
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
    for (id, player) in s.players().iter() {
        if !domestic || id == actor {
            cities.extend(player.cities_in_slot_order());
        }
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
        if !trade.is_empty() {
            route_pressure(rules, s, from, |dest, outgoing, modifier| {
                trade[dest.index()].include(outgoing, modifier)
            });
        }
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
            if let Some(entry) = trade.get_mut(to.index()) {
                let route = std::mem::take(entry);
                amount += route.total();
            }
            if amount > 0 && !blocked(s, target, faith, actor) {
                let minor = s
                    .players()
                    .get(target.owner)
                    .is_some_and(|p| p.kind == PlayerKind::CityState);
                benefits::change(rules, w, to, |c| c.add_pressure_q8(faith, amount));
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
