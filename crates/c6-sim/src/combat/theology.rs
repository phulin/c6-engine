//! Religious combat uses the normal damage rolls and an independent strength stat.
use super::modifiers;
use c6_core::{EntityId, UnitId};
use c6_rules::{Channel, CompiledRules};
use c6_state::{GameState, Unit, WorldMut};

/// Filter by carried faith before comparing base religious strength.
/// Equal strengths keep arrival order. A plot-only query has no attacker.
pub(super) fn target(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: c6_core::PlayerId,
    plot: c6_core::PlotId,
    attacker: Option<&Unit>,
) -> Option<super::CombatTarget> {
    let observer = s.players().get(actor)?;
    rt.units_at(plot)
        .filter_map(|id| s.units().get(id))
        .filter(|u| {
            u.owner != actor
                && !s.same_team(actor, u.owner)
                && u.religion.is_some()
                && r.unit(u.kind).religious_strength > 0
                && attacker.is_none_or(|a| a.religion != u.religion)
                && crate::visibility::sees_unit(r, s, observer, u)
        })
        .min_by_key(|u| std::cmp::Reverse(r.unit(u.kind).religious_strength))
        .map(|u| super::CombatTarget::Unit(u.id))
}

/// Defensive terrain is determined by the city's territory and the
/// strongest nearby Holy Site following this faith, even across borders.
fn terrain(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &crate::SimRuntime,
    unit: &Unit,
) -> i32 {
    // GetReligiousTerrainBonus reads the first religious occupant. It can
    // differ from the selected defender on a temporarily crowded tile.
    let Some(faith) = runtime
        .units_at(unit.plot)
        .filter_map(|id| state.units().get(id))
        .find(|u| rules.unit(u.kind).religious_strength > 0)
        .and_then(|u| u.religion)
    else {
        return 0;
    };
    let board = state.board();
    let territory = board
        .city_owner(unit.plot)
        .and_then(|id| state.cities().get(id))
        .filter(|c| c.majority_religion() == Some(faith))
        .map_or(0, |c| {
            if state
                .religions()
                .get(faith)
                .is_some_and(|r| r.holy_city == c.id)
            {
                15
            } else {
                5
            }
        });
    let site = board
        .geometry()
        .neighbors_raw(unit.plot)
        .into_iter()
        .filter_map(c6_core::PlotId::into_option)
        .chain(std::iter::once(unit.plot))
        .filter_map(|plot| {
            let district = state.districts().get(board.district(plot)?)?;
            if !district.completed
                || rules.district(district.kind).role != c6_rules::DistrictRole::HolySite
            {
                return None;
            }
            let city = state.cities().get(district.city)?;
            (city.majority_religion() == Some(faith))
                .then(|| crate::engine::healing::holy_site_faith(rules, state, district, city))
        })
        .max()
        .unwrap_or_default();
    territory + site
}

pub(super) fn strength(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &crate::SimRuntime,
    unit: &Unit,
    defender_plot: c6_core::PlotId,
    attacking: bool,
    observer: Option<c6_core::PlayerId>,
) -> i32 {
    let base = rules.unit(unit.kind).religious_strength as i32;
    let local = if attacking {
        0
    } else {
        terrain(rules, state, runtime, unit) + super::strength::fortification(unit.fortified_turns)
    };
    // Both flanking and support count the religious layer around the
    // defender by faith, regardless of ownership or Military Tradition.
    let adjacent = state
        .board()
        .geometry()
        .neighbors_raw(defender_plot)
        .into_iter()
        .filter_map(c6_core::PlotId::into_option)
        .flat_map(|plot| runtime.units_at(plot))
        .filter_map(|id| state.units().get(id))
        .filter(|u| {
            u.id != unit.id
                && u.religion == unit.religion
                && rules.unit(u.kind).layer_mask() == c6_rules::UnitDef::RELIGIOUS
                && observer
                    .and_then(|id| state.players().get(id))
                    .is_none_or(|p| {
                        p.id == u.owner || crate::visibility::sees_unit(rules, state, p, u)
                    })
        })
        .count() as i32;
    // Grand Inquisitor checks the owning city's majority on the defense
    // plot for both sides of a theological battle.
    let city_bonus = state
        .board()
        .city_owner(defender_plot)
        .and_then(|id| {
            let city = state.cities().get(id)?;
            (city.majority_religion()? == unit.religion?).then(|| {
                modifiers::sum_i32(
                    rules,
                    state,
                    c6_rules::TargetKind::City,
                    Channel::TheologicalStrength,
                    &modifiers::EvalContext::for_city(city.owner, id),
                )
            })
        })
        .unwrap_or_default();
    let congress = if unit
        .religion
        .is_some_and(|id| state.congress().world_religion(id) == Some(true))
        && state
            .players()
            .get(unit.owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Major)
    {
        10
    } else {
        0
    };
    (base
        + city_bonus
        + congress
        + local
        + 2 * adjacent
        + modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Unit,
            Channel::TheologicalStrength,
            &modifiers::EvalContext::for_unit(unit.owner, unit.id, defender_plot),
        ))
    .max(1)
}

/// ResolveReligiousUnitVsUnitCombat places the winner before the pressure
/// pulse. A second defender on any layer (including a military escort)
/// prevents entry. No civilian capture occurs on the religious layer.
pub(super) fn advance(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &crate::SimRuntime,
    attacker: UnitId,
    defender: UnitId,
) {
    let s = w.state();
    let u = s.units().get(attacker).unwrap();
    let to = s.units().get(defender).unwrap().plot;
    if super::district::target(r, s, u.owner, to).is_some()
        || rt
            .units_at(to)
            .filter(|id| *id != defender)
            .filter_map(|id| s.units().get(id))
            .any(|other| {
                let d = r.unit(other.kind);
                d.is_combat() || d.religious_strength > 0
            })
    {
        return;
    }
    let step = crate::movement::StepPlan {
        unit: attacker,
        from: u.plot,
        to,
        cost: u.movement,
        parked: false,
        next_embarked: s.units().get(defender).unwrap().embarked,
        triggers_zoc: false,
        exit_cost: c6_core::MovementPoints::ZERO,
    };
    crate::movement::move_and_spend(r, w, step);
}

pub(super) fn victory(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    winner: UnitId,
    loser: UnitId,
    mode: c6_rules::AttackMode,
) {
    use c6_rules::{AttackMode, RuleFlag};
    let s = world.state();
    let (Some(victor), Some(loser)) = (s.units().get(winner), s.units().get(loser).copied()) else {
        return;
    };
    if mode != AttackMode::Theological
        && !modifiers::has_ability(rules, s, victor, RuleFlag::LandVictorySpread)
    {
        return;
    }
    if !s.players().get(loser.owner).is_some_and(|p| {
        matches!(
            p.kind,
            c6_state::PlayerKind::Major | c6_state::PlayerKind::CityState
        )
    }) {
        return;
    }
    let Some(player) = s.players().get(victor.owner) else {
        return;
    };
    let gain = victor
        .religion
        .or(player.religion)
        .or_else(|| crate::progression::culture::majority_religion(s, player));
    let center = victor.plot;
    if mode == AttackMode::Theological && modifiers::has_ability(rules, s, &loser, RuleFlag::Martyr)
    {
        crate::progression::works::relic(rules, world, loser.owner, loser.id);
    }
    spread(rules, world, gain, &loser, center, 250);
}

pub(super) fn condemn(rules: &CompiledRules, world: &mut WorldMut<'_>, loser: &Unit) {
    spread(rules, world, None, loser, loser.plot, 125);
}

fn spread(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    gain: Option<c6_core::ReligionId>,
    loser: &Unit,
    center: c6_core::PlotId,
    amount: i32,
) {
    let loss = loser.religion.filter(|_| {
        !modifiers::has_ability(
            rules,
            world.state(),
            loser,
            c6_rules::RuleFlag::MonasticIsolation,
        )
    });
    if loss.is_none() && gain.is_none() {
        return;
    }
    // City conversion can claim victory immediately. Follow player order
    // and each player's city order, including after ownership changes.
    for i in 0..world.state().players().slot_count() {
        let owner = c6_core::PlayerId::from_index(i);
        let Some(p) = world.state().players().get(owner) else {
            continue;
        };
        for j in 0..p.cities.len() {
            let id = world.state().players().get(owner).unwrap().cities[j];
            let Some(city) = world.state().cities().get(id) else {
                continue;
            };
            if world.state().board().geometry().distance(center, city.plot) > 6 {
                continue;
            }
            use crate::progression::religion::benefits::{
                combat_pressure_allowed, protected_religion,
            };
            let protected = protected_religion(world.state(), city);
            let gain = gain.filter(|&faith| combat_pressure_allowed(world.state(), city, faith));
            // Pressure loss can initiate a third religion before the victor's gain.
            if let Some(loss) = loss.filter(|&faith| Some(faith) != protected) {
                crate::progression::religion::benefits::change(rules, world, id, |c| {
                    c.remove_pressure_q8(loss, amount * 256)
                });
            }
            if let Some(gain) = gain {
                crate::progression::religion::benefits::change(rules, world, id, |c| {
                    c.add_religion_pressure(gain, amount)
                });
            }
        }
    }
}
