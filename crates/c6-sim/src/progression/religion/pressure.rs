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

fn route_pressure(
    rules: &CompiledRules,
    s: &GameState,
    source: CityId,
    by_city: &mut [TradePressure],
) {
    for (_, route) in s.trade_routes().iter() {
        let (target, base) = if route.origin == source {
            (&mut by_city[route.destination.index()].outgoing, 256)
        } else if route.destination == source {
            (&mut by_city[route.origin.index()].returning, 128)
        } else {
            continue;
        };
        let modifier = player_bonus(rules, s, route.owner, Channel::TradePressurePercent);
        *target = base + base * modifier / 100;
    }
}

pub fn settle_pressure(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let Some(faith) = s.players().get(actor).and_then(|p| p.religion) else {
        return;
    };
    let Some(religion) = s.religions().get(faith) else {
        return;
    };
    let holy = religion.holy_city;
    let range = PASSIVE_PRESSURE_RADIUS.saturating_add_signed(player_bonus(
        rules,
        s,
        actor,
        Channel::PressureRange,
    ));

    // Only the order is stable. Read the actual majority when visiting each city.
    let mut cities = Vec::with_capacity(s.cities().len());
    for (_, player) in s.players().iter() {
        cities.extend_from_slice(&player.cities);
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
        let source_owner = source.owner;
        let base = local_pressure(rules, s, source, holy);
        if !trade.is_empty() {
            route_pressure(rules, s, from, &mut trade);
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
                amount += route.outgoing + route.returning;
            }
            if amount > 0 && !blocked(s, target, faith, actor) {
                if s.diplomacy()
                    .ally_at_level(source_owner, Alliance::Religious, 3)
                    .and_then(|id| s.players().get(id)?.religion)
                    .is_some_and(|ally_religion| target.followers(ally_religion) == 0)
                {
                    amount = amount * (256 + 20 * 256 / 100) / 256;
                }
                benefits::change(rules, w, to, |c| c.add_pressure_q8(faith, amount));
            }
        }
    }
}
