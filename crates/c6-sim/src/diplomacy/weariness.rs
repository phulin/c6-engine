//! XP2 combat accrual and player-turn war weariness allocations.
use crate::WorldMut;
use crate::combat::{
    AttackPlan, CombatTarget,
    weapons::{Launcher, Strike},
};
use crate::modifiers::{self, EvalContext};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, Channel, CompiledRules, TargetKind};
use crate::state::{GameState, PlayerKind};

/// Combat members retain their original players. The combat plot, on the
/// other hand, is queried after combat and can already belong to the victor.
pub(crate) struct Battle {
    attacker: PlayerId,
    defender: PlayerId,
    plot: PlotId,
    units: [bool; 2],
    wmd: bool,
}

impl Battle {
    fn new(
        s: &GameState,
        a: PlayerId,
        d: PlayerId,
        plot: PlotId,
        units: [bool; 2],
        wmd: bool,
    ) -> Option<Self> {
        if a == d
            || [a, d].into_iter().any(|owner| {
                s.players()
                    .get(owner)
                    .is_none_or(|p| p.kind != PlayerKind::Major)
            })
        {
            return None;
        }
        Some(Self {
            attacker: a,
            defender: d,
            plot,
            units,
            wmd,
        })
    }
    pub(crate) fn unit(s: &GameState, a: PlayerId, plan: AttackPlan) -> Option<Self> {
        if plan.mode == AttackMode::Theological {
            return None;
        }
        let (d, is_unit) = match plan.target {
            CombatTarget::Unit(id) => (s.units().get(id)?.owner, true),
            CombatTarget::City(id) => (s.cities().get(id)?.owner, false),
            CombatTarget::District(_) | CombatTarget::Location(_) => {
                (s.board().owner(plan.target_plot)?, false)
            }
        };
        Self::new(s, a, d, plan.target_plot, [true, is_unit], false)
    }
    pub(crate) fn strike(s: &GameState, city: CityId, target: UnitId) -> Option<Self> {
        let u = s.units().get(target)?;
        Self::new(
            s,
            s.cities().get(city)?.owner,
            u.owner,
            u.plot,
            [false, true],
            false,
        )
    }
    pub(crate) fn weapon(s: &GameState, a: PlayerId, strike: Strike) -> Option<Self> {
        Self::new(
            s,
            a,
            s.board().owner(strike.target)?,
            strike.target,
            [matches!(strike.launcher, Launcher::Unit(_)), false],
            true,
        )
    }
    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        w: &mut WorldMut<'_>,
        attacker_dead: bool,
        defender_dead: bool,
    ) {
        let (a, d) = (self.attacker, self.defender);
        let home = |id| {
            w.state()
                .board()
                .owner(self.plot)
                .is_some_and(|o| o == id || w.state().diplomacy().get(id, o).alliance)
        };
        // The defender subtracts the raw percentage without era scaling.
        let war = |actor| {
            w.state().diplomacy().war_cause(a, d).map_or(0, |cause| {
                super::war::warmonger_percent(r, w.state(), actor, cause)
            })
        };
        let era = (w.state().world_era() as i32).min(4) * 6;
        for (player, opponent, home, dead, multiplier, nuclear) in [
            (
                a,
                d,
                self.units[0] && home(a),
                attacker_dead,
                16 + war(a) * era / 100,
                self.wmd,
            ),
            (
                d,
                a,
                self.units[1] && home(d),
                defender_dead,
                16 - war(d),
                false,
            ),
        ] {
            if multiplier <= 0 {
                continue;
            }
            let mut ctx = EvalContext::for_player(player);
            ctx.plot.friendly = Some(home);
            let pct = modifiers::sum_i32(
                r,
                w.state(),
                TargetKind::Player,
                Channel::WearinessPercent,
                &ctx,
            );
            let base = 2 - i32::from(home) + 3 * i32::from(dead) + 10 * i32::from(nuclear);
            // XP2 supplies +50 to the overall multiplier, despite
            // the description promising reduced weariness.
            let pct = pct
                + 50 * w
                    .state()
                    .congress()
                    .emergency_rewards
                    .iter()
                    .filter(|e| {
                        !e.success
                            && e.key.kind == crate::state::congress::EmergencyKind::Betrayal
                            && e.key.target == player
                            && e.members
                                .iter()
                                .any(|m| w.state().is_at_war(player, m.player))
                    })
                    .count() as i32;
            let points = base * multiplier * (100 + pct).max(0) / 100;
            if points > 0 {
                w.change_weariness(player, opponent, points);
            }
        }
    }
}

/// Decay precedes allocation. Fractions of 400 never combine across opponents.
pub fn settle(w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let Some(p) = s
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let mut rivals = Vec::new();
    for (id, other) in s.players().iter() {
        let rel = s.diplomacy().get(actor, id);
        if id == actor || !other.alive || other.kind != PlayerKind::Major || rel.weariness <= 0 {
            continue;
        }
        let decay = if !rel.met {
            0
        } else if rel.at_war {
            50
        } else {
            200
        };
        rivals.push((id, rel.at_war, rel.weariness, decay.min(rel.weariness)));
    }
    if rivals.is_empty()
        && p.cities.iter().all(|&id| {
            s.cities()
                .get(id)
                .is_none_or(|c| c.weariness_amenities == 0)
        })
    {
        return;
    }
    let mut cities: Vec<_> = p
        .cities_in_slot_order()
        .filter_map(|id| {
            s.cities().get(id).map(|c| {
                (
                    id,
                    c.original_owner,
                    c.population,
                    c.weariness_amenities,
                    0u16,
                )
            })
        })
        .collect();
    // Equal populations retain the owning player's city order. A captured
    // city keeps its global CityId here, unlike XP2's new local city.
    cities.sort_by_key(|&(_, _, pop, _, _)| std::cmp::Reverse(pop));
    let mut excess = 0;
    for &(rival, war, total, decay) in &rivals {
        if decay > 0 {
            w.change_weariness(actor, rival, -decay);
        }
        let mut loss = (total - decay) / 400;
        for &mut (_, founder, pop, _, ref mut penalty) in &mut cities {
            if loss == 0 {
                break;
            }
            if founder != rival || pop == 0 {
                continue;
            }
            let cap = pop.div_ceil(2) + if war { 3 } else { 1 };
            *penalty = loss.min(i32::from(cap)) as u16;
            loss -= i32::from(*penalty);
        }
        excess += loss;
    }
    for own in [false, true] {
        for &mut (_, founder, pop, _, ref mut penalty) in &mut cities {
            if excess == 0 {
                break;
            }
            if pop == 0
                || (founder == actor) != own
                || rivals
                    .iter()
                    .any(|&(rival, _, total, decay)| rival == founder && total > decay)
            {
                continue;
            }
            let cap = pop.div_ceil(2) + u16::from(!own);
            *penalty = excess.min(i32::from(cap)) as u16;
            excess -= i32::from(*penalty);
        }
    }
    for (city, _, _, previous, loss) in cities {
        if previous != loss {
            w.edit_city(city, |c| c.weariness_amenities = loss);
        }
    }
}
