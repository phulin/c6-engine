//! XP2 coastal raids target a neighboring land plot without moving the ship.
use super::actions::{self, PillagePlan};
use crate::{GameEvent, SimRuntime, modifiers, movement, world::activate_site};
use c6_core::EntityId;
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, Domain, FormationClass, RuleFlag};
use c6_state::{GameState, StandingOrder, WorldMut};

#[derive(Clone, Copy, Debug)]
enum Target {
    Capture(UnitId),
    Destroy(UnitId),
    Retreat(Option<movement::transfer::Transfer>),
    Site,
    Pillage(PillagePlan),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan {
    player: PlayerId,
    unit: UnitId,
    plot: PlotId,
    advanced: bool,
    bonus: i32,
    target: Target,
}

pub(crate) fn prepare(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    player: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> Option<Plan> {
    let ship = s.units().get(unit)?;
    let def = r.unit(ship.kind);
    let b = s.board();
    if ship.owner != player
        || !def.is_combat()
        || def.domain != Domain::Sea
        || !b.terrain(ship.plot).is_water()
        || plot.index() >= b.plot_count()
        || !b.geometry().is_adjacent(ship.plot, plot)
        || !b.is_passable_land(plot)
        || b.owner(plot) == Some(player)
        || b.district(plot)
            .and_then(|id| s.districts().get(id))
            .is_some_and(|d| r.district(d.kind).defensible)
        || !modifiers::has_ability(r, s, ship, RuleFlag::ConductCoastalRaid)
    {
        return None;
    }
    let advanced = modifiers::has_ability(r, s, ship, RuleFlag::AdvancedCoastalRaid);
    let cost = if advanced {
        MovementPoints::ZERO
    } else if def.flags.advanced_pillaging
        || modifiers::has_ability(r, s, ship, RuleFlag::AdvancedPillaging)
    {
        MovementPoints::from_whole(1)
    } else {
        MovementPoints::from_whole(3)
    };
    if ship.movement < cost && ship.movement < movement::max_movement(r, s, unit) {
        return None;
    }

    // Civilian capture takes priority, but a defender or neutral
    // occupant anywhere on this layer vetoes the raid.
    let mut first = None;
    let mut capturable = false;
    for id in rt.units_at(plot) {
        let other = s.units().get(id)?;
        let od = r.unit(other.kind);
        if od.layer_mask() != def.layer_mask() {
            continue;
        }
        if od.is_combat() || !s.is_at_war(player, other.owner) {
            return None;
        }
        capturable |= od.religious_strength == 0;
        first.get_or_insert(id);
    }
    let target = if let Some(id) = first {
        let other = s.units().get(id)?;
        let od = r.unit(other.kind);
        if !capturable && raidable_tile(r, s, player, unit, plot, cost).is_none() {
            return None;
        }
        if od.formation == FormationClass::Support {
            Target::Destroy(id)
        } else if od.flags.capturable_civilian {
            Target::Capture(id)
        } else {
            Target::Retreat(movement::transfer::retreat(r, s, rt, other))
        }
    } else {
        raidable_tile(r, s, player, unit, plot, cost)?
    };
    let bonus = modifiers::unit_bonus(r, s, ship, Channel::RaidGold).max(0);
    Some(Plan {
        player,
        unit,
        plot,
        advanced,
        bonus,
        target,
    })
}

fn raidable_tile(
    r: &CompiledRules,
    s: &GameState,
    player: PlayerId,
    unit: UnitId,
    plot: PlotId,
    cost: MovementPoints,
) -> Option<Target> {
    let b = s.board();
    if b.improvement_owner(plot) == Some(player)
        || b.owner(plot)
            .is_some_and(|owner| !s.is_at_war(player, owner))
    {
        return None;
    }
    if b.has_camp(plot) || b.has_village(plot) {
        (!b.is_improvement_pillaged(plot)).then_some(Target::Site)
    } else {
        actions::prepare_plunder(r, s, player, unit, plot, cost)
            .ok()
            .map(Target::Pillage)
    }
}

impl Plan {
    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        w: &mut WorldMut<'_>,
        events: &mut Vec<GameEvent>,
    ) {
        let Self {
            player,
            unit,
            plot,
            advanced,
            bonus,
            target,
        } = self;
        match target {
            Target::Capture(id) => {
                // TryCaptureUnit creates a new unit on the shore. The old
                // instance passed back to the operation is already dying.
                let previous = w.remove_unit(id).expect("validated captive");
                let ship = w.state().units().get(unit).expect("validated raider");
                let replacement =
                    crate::world::spawn_unit(r, w, player, previous.kind, plot, ship.tribe);
                w.record_capture(replacement, previous.owner);
                activate_site(r, w, plot, Some(replacement));
                w.edit_unit(replacement, |u| {
                    if previous.charges > 0 {
                        u.charges = previous.charges;
                    }
                    u.hp = previous.hp;
                    u.embarked = previous.embarked;
                    u.religion = previous.religion;
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
            Target::Destroy(id) => {
                w.remove_unit(id);
            }
            Target::Retreat(dest) => {
                if let Some(transfer) = dest {
                    transfer.apply(w);
                }
            }
            Target::Site => {
                if !activate_site(r, w, plot, Some(unit)) {
                    w.set_improvement_pillaged(plot, true);
                }
            }
            Target::Pillage(plan) => events.extend(actions::apply_pillage(r, w, player, plan)),
        }
        if matches!(target, Target::Site | Target::Pillage(_))
            && bonus > 0
            && let Some(mut p) = w.player_mut(player)
        {
            p.gold += 100 * i64::from(bonus);
        }
        w.edit_unit(unit, |u| {
            u.standing_order = StandingOrder::None;
            u.acted_this_turn = true;
            if !advanced {
                u.movement = MovementPoints::ZERO;
            }
        });
    }
}

/// The target list excludes neutral territory even for an explicit
/// civilian capture that would otherwise be legal there.
pub fn targets<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    rt: &'a SimRuntime,
    player: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = PlotId> + 'a {
    s.units()
        .get(unit)
        .filter(|u| u.owner == player)
        .into_iter()
        .flat_map(move |u| s.board().geometry().neighbors_raw(u.plot))
        .filter_map(PlotId::into_option)
        .filter(move |&p| {
            s.players()
                .get(player)
                .is_some_and(|who| who.visible.contains(p.index()))
                && s.board()
                    .owner(p)
                    .is_none_or(|owner| s.is_at_war(player, owner))
                && prepare(r, s, rt, player, unit, p).is_some()
        })
}
