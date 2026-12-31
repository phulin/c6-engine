//! Operation team forecasts differ from tactical exchanges. Only weapon
//! ratings enter this average, without line of sight, wounds or fire orders.
use super::*;
use c6_sim::combat::{COMBAT_FORECAST_ROLL, compute_damage};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

pub(super) fn endangered(
    v: &PlayerView<'_>,
    targets: &mut Targets,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
) -> bool {
    let def = v.rules().unit(u.kind);
    let horizon = team::horizon(v, u);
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
            // FindBattleLinesAgainst walks the target list. A covered
            // support or another combatant on the same plot is not a
            // second independent attacker.
            if d > horizon
                || !v.rules().unit(enemy.kind).is_combat()
                || v.visible_target(AttackMode::Melee, enemy.plot)
                    != Some(CombatTarget::Unit(enemy.id))
            {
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
        && (incoming + conditional <= threshold || targets.influence.get(q)[u.plot.index()] == 0)
    {
        return false;
    }
    if !def.is_combat() {
        return u.escort.is_none()
            && !v.owned_units().any(|(id, a)| {
                id != u.id && a.plot == u.plot && v.rules().unit(a.kind).on_primary_layer()
            })
            && !v
                .iter_visible_foreign_units()
                .any(|a| a.plot == u.plot && v.rules().unit(a.kind).on_primary_layer());
    }
    true
}

impl Activation {
    pub(super) fn evacuate(
        &mut self,
        v: &PlayerView<'_>,
        u: &Unit,
        target: PlotId,
        operations: &[crate::npc::NpcOperation],
        q: &mut SpatialQueries<'_>,
        danger: &mut Influence,
    ) -> Option<Command> {
        let id = u.id;
        if v.owned_cities().any(|(_, c)| c.plot == u.plot)
            || v.iter_visible_foreign_cities().any(|c| c.plot == u.plot)
        {
            return None;
        }
        let power = danger.get(q);
        // Processing is unconditional, even with no legal retreat.
        self.done.push(id);
        let retain = u.can_promote() && (Unit::MAX_HP - u.hp) * 100 >= 33 * Unit::MAX_HP;
        let to = workers::safest_towards(v, u, self.stops(u.id), power, &[], Some(target), retain)?;
        let cmd = movement(v, u, q.ordered(id, to, MovePolicy::MOVE)?)?;
        // A prior route or volley may include this unit or its old
        // neighbors. Recompute against the post-move board next step.
        self.replan();
        self.queue(PendingStep::FinishAt {
            unit: PendingActor::for_unit(v, operations, id),
            to,
        });
        Some(cmd)
    }
}
