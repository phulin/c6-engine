//! Religious combat uses the normal damage rolls and an independent strength stat.
use super::modifiers;
use crate::WorldMut;
use crate::state::{GameState, Unit};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules};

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

/// A hypothetical exchange ignores range and movement but still selects
/// a visible religious rival of the attacking unit's carried faith.
pub fn projected_target(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    unit: &Unit,
    plot: PlotId,
) -> Option<super::CombatTarget> {
    unit.religion?;
    target(r, s, rt, unit.owner, plot, Some(unit))
}

/// Defensive terrain is determined by the city's territory and the
/// strongest nearby Holy Site following this faith, even across borders.
fn terrain(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &crate::SimRuntime,
    unit: &Unit,
    plot: PlotId,
    viewer: Option<&crate::state::Player>,
) -> i32 {
    // GetReligiousTerrainBonus reads the first religious occupant. It can
    // differ from the selected defender on a temporarily crowded tile.
    // A projected arrival is last in stack order. A hidden occupant
    // cannot supply the first faith for that comparison.
    let Some(faith) = runtime
        .units_at(plot)
        .filter_map(|id| state.units().get(id))
        .find(|u| {
            rules.unit(u.kind).religious_strength > 0
                && viewer.is_none_or(|p| {
                    u.owner == p.id || crate::visibility::sees_unit(rules, state, p, u)
                })
        })
        .map_or(unit.religion, |u| u.religion)
    else {
        return 0;
    };
    let board = state.board();
    let territory = board
        .city_owner(plot)
        .filter(|_| viewer.is_none_or(|p| p.visible.contains(plot.index())))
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
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(c6_core::PlotId::into_option)
        .chain(std::iter::once(plot))
        .filter(|p| viewer.is_none_or(|v| v.visible.contains(p.index())))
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
    attacker_plot: PlotId,
    defender_plot: PlotId,
    attacking: bool,
    observer: Option<c6_core::PlayerId>,
) -> i32 {
    let base = rules.unit(unit.kind).religious_strength as i32;
    let viewer = observer.and_then(|id| state.players().get(id));
    let memory = viewer
        .filter(|p| !p.visible.contains(defender_plot.index()))
        .map(|p| p.remembered[defender_plot.index()]);
    let local = if attacking {
        0
    } else {
        let turns = if unit.plot == defender_plot {
            unit.fortified_turns
        } else {
            crate::movement::placement::defenses(rules, state, defender_plot, memory).1
        };
        terrain(rules, state, runtime, unit, defender_plot, viewer)
            + super::strength::fortification(turns)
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
                && viewer.is_none_or(|p| {
                    p.id == u.owner || crate::visibility::sees_unit(rules, state, p, u)
                })
        })
        .count() as i32;
    // Grand Inquisitor checks the owning city's majority on the defense
    // plot for both sides of a theological battle.
    let city_bonus = state
        .board()
        .city_owner(defender_plot)
        .filter(|_| memory.is_none())
        .and_then(|id| {
            let city = state.cities().get(id)?;
            (city.majority_religion()? == unit.religion?).then(|| {
                city.inherited_religion.combat_strength
                    + modifiers::sum_i32(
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
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
    {
        10
    } else {
        0
    };
    // The territorial ability reads the battle tile on both sides.
    // Guru guidance instead follows the combatant's own position.
    let plot = if attacking {
        attacker_plot
    } else {
        defender_plot
    };
    let mut ctx = modifiers::EvalContext::for_unit(unit.owner, unit.id, plot);
    ctx.unit.aura_observer = observer;
    ctx.plot.ground = Some(memory.map_or_else(
        || {
            (
                state.board().feature(defender_plot).vegetation(),
                state.board().owner(defender_plot) == Some(unit.owner),
            )
        },
        |m| (m.feature.vegetation(), m.owner() == Some(unit.owner)),
    ));
    ctx.plot.friendly = Some(
        memory.map_or_else(|| state.board().owner(defender_plot), |m| m.owner())
            == Some(unit.owner),
    );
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
            &ctx,
        ))
    .max(1)
}

/// ResolveReligiousUnitVsUnitCombat places the winner before the pressure
/// pulse. A second defender on any layer (including a military escort)
/// prevents entry. No civilian capture occurs on the religious layer.
pub(super) fn approach(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,

    attacker: UnitId,
    defender: UnitId,
) {
    let s = w.state();
    let u = s.units().get(attacker).unwrap();
    let to = s.units().get(defender).unwrap().plot;
    let edge =
        crate::movement::religious_approach(r, s, u, to).expect("validated religious approach");
    if s.units().get(defender).unwrap().hp > 0
        || super::district::target(r, s, u.owner, to).is_some()
        || w.runtime()
            .units_at(to)
            .filter(|id| *id != defender)
            .filter_map(|id| s.units().get(id))
            .any(|other| {
                let d = r.unit(other.kind);
                d.is_combat() || d.religious_strength > 0
            })
    {
        // Even when the formation stays put, ChangeMovesRemaining
        // precedes FinishMoves and consumes every member's recovery.
        for id in s.escort_group(attacker).members() {
            super::advance::charge(r, w, id, edge.cost);
        }
        return;
    }
    let step = crate::movement::StepPlan {
        unit: attacker,
        from: u.plot,
        to,
        cost: edge.cost,
        parked: false,
        next_embarked: edge.next_embarked,
        triggers_zoc: false,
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
            crate::state::PlayerKind::Major | crate::state::PlayerKind::CityState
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
    let actor = victor.owner;
    if mode == AttackMode::Theological && modifiers::has_ability(rules, s, &loser, RuleFlag::Martyr)
    {
        crate::progression::works::relic(
            rules,
            world,
            loser.owner,
            loser.id,
            crate::state::works::RelicSource::ReligiousUnit,
        );
    }
    spread(rules, world, actor, gain, &loser, center, 250);
}

pub(super) fn condemn(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    loser: &Unit,
) {
    spread(rules, world, actor, None, loser, loser.plot, 125);
}

fn spread(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    gain: Option<c6_core::ReligionId>,
    loser: &Unit,
    center: c6_core::PlotId,
    amount: i32,
) {
    // ApplyReligiousCombatImpact reads the founder of the losing faith.
    // The dead unit can have a different owner and may already be detached.
    let loss = loser.religion.filter(|&id| {
        world.state().religions().get(id).is_some_and(|faith| {
            !modifiers::has_flag(
                rules,
                world.state(),
                c6_rules::RuleFlag::MonasticIsolation,
                &modifiers::EvalContext::for_player(faith.founder),
            )
        })
    });
    crate::progression::religion::benefits::nearby_pressure(
        rules,
        world,
        center,
        gain,
        loss.map(|faith| (faith, actor)),
        amount,
    );
}
