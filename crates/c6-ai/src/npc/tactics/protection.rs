//! Operation team forecasts differ from tactical exchanges. Only weapon
//! ratings enter this average, without line of sight, wounds or fire orders.
use super::*;
use c6_sim::combat::{COMBAT_FORECAST_ROLL, compute_damage};
use c6_state::{Expedition, Tribe};

fn endangered(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    danger: &mut Option<Vec<u16>>,
) -> bool {
    let def = v.rules().unit(u.kind);
    let horizon = 2 * u32::from(def.base_movement);
    let defense = v.observed_weapon(u.id, AttackMode::Melee).unwrap_or(0);
    let average = |power| {
        compute_damage(
            power,
            defense,
            COMBAT_FORECAST_ROLL,
            i32::from(Unit::MAX_HP),
        )
    };
    // Adjacent same-owner units on the member's layer suppress only
    // the unit contribution. The neighbor need not itself be military.
    let mut incoming: i32 = v.threatening_batteries(u.id).map(average).sum();
    if !v.own_layer_support(u.id) {
        for enemy in v.iter_visible_foreign_units() {
            let d = v.distance(u.plot, enemy.plot);
            if d > horizon || !v.rules().unit(enemy.kind).is_combat() {
                continue;
            }
            let Some(t) = v.visible_threat(enemy.id) else {
                continue;
            };
            if c6_core::MovementPoints::from_whole(d) > t.max_movement && d > t.reach.unwrap_or(0) {
                continue;
            }
            if !attacks::high_priority(v, t)
                && danger.get_or_insert_with(|| q.observed_influence())[u.plot.index()] == 0
            {
                continue;
            }
            let power = [AttackMode::Melee, AttackMode::Ranged]
                .into_iter()
                .filter_map(|mode| v.observed_weapon(enemy.id, mode))
                .max()
                .unwrap_or(0);
            incoming += if defense > 0 {
                average(power)
            } else {
                // COMBAT_MIN_CIVILIAN_DAMAGE_PERCENT
                65 * i32::from(Unit::MAX_HP) / 100
            };
        }
    }
    if incoming > 0 && !def.is_combat() {
        return u.escort.is_none()
            && !v
                .owned_units()
                .any(|(id, a)| id != u.id && a.plot == u.plot)
            && !v.iter_visible_foreign_units().any(|a| a.plot == u.plot);
    }
    incoming > i32::from(u.hp)
}

impl NpcAiState {
    pub(in crate::npc) fn finish_retreat(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        let (unit, to) = self.activation.retreat.take()?;
        let u = v.own_unit(unit)?;
        (u.plot == to && !u.movement.is_zero())
            .then_some(Command::Movement(MovementOrder::SkipUnit { unit }))
    }

    pub(super) fn evacuate(
        &mut self,
        v: &PlayerView<'_>,
        tribe: &Tribe,
        e: &Expedition,
        q: &mut SpatialQueries<'_>,
        danger: &mut Option<Vec<u16>>,
    ) -> Option<Command> {
        for &id in &e.members {
            let Some(u) = v.own_unit(id) else { continue };
            if !self.activation.available(id)
                || !tribe.defending_member(v.turn(), u)
                || v.rules().unit(u.kind).bombard > 0
                || v.owned_cities().any(|(_, c)| c.plot == u.plot)
                || v.iter_visible_foreign_cities().any(|c| c.plot == u.plot)
                || !endangered(v, u, q, danger)
            {
                continue;
            }
            let power = danger.get_or_insert_with(|| q.observed_influence());
            let Some(to) = workers::safest_towards(v, u, q, power, &[], Some(e.target.plot)) else {
                continue;
            };
            let Some(cmd) = q.take_path_to(id, to).and_then(|path| movement(v, u, path)) else {
                continue;
            };
            // A prior route or volley may include this unit or its old
            // neighbors. Recompute against the post-move board next step.
            self.activation.replan();
            self.activation.done.push(id);
            self.activation.retreat = Some((id, to));
            return Some(cmd);
        }
        None
    }
}
