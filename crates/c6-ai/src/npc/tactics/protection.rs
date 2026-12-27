//! Operation team forecasts differ from tactical exchanges. Only weapon
//! ratings enter this average, without line of sight, wounds or fire orders.
use super::*;
use c6_sim::combat::{COMBAT_FORECAST_ROLL, compute_damage};
use c6_state::Expedition;

fn endangered(
    v: &PlayerView<'_>,
    targets: &Targets,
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
    // All lower-priority hits share the *same* influence gate at this
    // position. Materialize its map only if the gate decides the result.
    let mut conditional = 0;
    if !v.own_layer_support(u.id) {
        for enemy in &targets.enemies {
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
            let power = [AttackMode::Melee, AttackMode::Ranged]
                .into_iter()
                .filter_map(|mode| v.observed_weapon(enemy.id, mode))
                .max()
                .unwrap_or(0);
            let damage = if defense > 0 {
                average(power)
            } else {
                // COMBAT_MIN_CIVILIAN_DAMAGE_PERCENT
                65 * i32::from(Unit::MAX_HP) / 100
            };
            if attacks::high_priority(v, t) {
                incoming += damage;
            } else {
                conditional += damage;
            }
        }
    }
    let threshold = if def.is_combat() { i32::from(u.hp) } else { 0 };
    if incoming <= threshold
        && (incoming + conditional <= threshold
            || danger.get_or_insert_with(|| q.take_observed_influence())[u.plot.index()] == 0)
    {
        return false;
    }
    if !def.is_combat() {
        return u.escort.is_none()
            && !v
                .owned_units()
                .any(|(id, a)| id != u.id && a.plot == u.plot)
            && !v.iter_visible_foreign_units().any(|a| a.plot == u.plot);
    }
    true
}

impl MinorSeat {
    pub(super) fn evacuate(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        u: &Unit,
        e: &Expedition,
        q: &mut SpatialQueries<'_>,
        danger: &mut Option<Vec<u16>>,
    ) -> Option<Command> {
        let id = u.id;
        if !endangered(v, targets, u, q, danger)
            || v.owned_cities().any(|(_, c)| c.plot == u.plot)
            || v.iter_visible_foreign_cities().any(|c| c.plot == u.plot)
        {
            return None;
        }
        let power = danger.get_or_insert_with(|| q.take_observed_influence());
        let to = workers::safest_towards(v, u, q, power, &[], Some(e.target.plot))?;
        let cmd = movement(v, u, q.take_path_to(id, to)?)?;
        // A prior route or volley may include this unit or its old
        // neighbors. Recompute against the post-move board next step.
        self.activation.replan();
        self.activation.done.push(id);
        self.activation.queue(PendingStep::Retreat {
            unit: PendingActor::for_unit(v, &self.operations, id),
            to,
        });
        Some(cmd)
    }
}
