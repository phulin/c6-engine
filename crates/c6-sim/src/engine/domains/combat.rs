use crate::combat::strikes::Site;
use crate::combat::{CombatOutcome, strikes};
use crate::engine::{CommandError, GameEvent, Simulator};
use crate::world::barbarians::{deals, interaction};
use crate::{combat, economy};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::AttackMode;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatOrder {
    Attack {
        attacker: UnitId,
        mode: AttackMode,
        plot: PlotId,
    },
    DistrictStrike {
        district: c6_core::DistrictId,
        target: UnitId,
    },
    CityStrike {
        city: CityId,
        target: UnitId,
    },
    CondemnHeretic {
        unit: UnitId,
    },
    PlunderTradeRoute {
        unit: UnitId,
    },
    ClanDeal {
        camp: PlotId,
        deal: c6_rules::barbarians::ClanDeal,
    },
    RaidClan {
        unit: UnitId,
    },
    DisperseClan {
        unit: UnitId,
    },
    Pillage {
        unit: UnitId,
    },
    CoastalRaid {
        unit: UnitId,
        plot: PlotId,
    },
    PillageRoute {
        unit: UnitId,
    },
    PriorityTarget {
        attacker: UnitId,
        plot: PlotId,
    },
    /// A plot-based aircraft operation can wait for movement to refresh.
    AirAttack {
        attacker: UnitId,
        plot: PlotId,
    },
    /// Fire now or hold the plot order until movement refreshes.
    RangeAttack {
        attacker: UnitId,
        plot: PlotId,
    },
}

pub(in crate::engine) enum Plan {
    Attack(combat::AttackPlan),
    HoldAttack(UnitId, c6_state::StandingOrder),
    Strike(combat::strikes::StrikePlan),
    Occupation(UnitId, combat::occupation::Action),
    Clan(interaction::Plan),
    Deal(deals::Plan),
    Pillage(economy::actions::PillagePlan),
    PillageRoute(economy::routes::PillageRoute),
    CoastalRaid(economy::coastal_raid::Plan),
}

impl Simulator {
    pub(in crate::engine) fn prepare_combat(
        &self,
        actor: PlayerId,
        command: &CombatOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            CombatOrder::RangeAttack { attacker, plot }
            | CombatOrder::AirAttack { attacker, plot } => {
                let air = matches!(command, CombatOrder::AirAttack { .. });
                let prepare = if air {
                    combat::air_order
                } else {
                    combat::range_order
                };
                Ok(
                    match prepare(
                        &self.rules,
                        &self.state,
                        &self.runtime,
                        actor,
                        *attacker,
                        *plot,
                    )? {
                        Some(plan) => Plan::Attack(plan),
                        None => Plan::HoldAttack(
                            *attacker,
                            if air {
                                c6_state::StandingOrder::HeldAirAttack {
                                    plot: *plot,
                                    resume_patrol: self
                                        .state
                                        .flight(*attacker)
                                        .is_some_and(|f| f.patrol.is_some()),
                                }
                            } else {
                                c6_state::StandingOrder::HeldRangeAttack { plot: *plot }
                            },
                        ),
                    },
                )
            }
            CombatOrder::PriorityTarget { attacker, plot } => {
                Ok(Plan::Attack(combat::prepare_priority_target(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *attacker,
                    *plot,
                )?))
            }
            CombatOrder::Attack {
                attacker,
                mode,
                plot,
            } => Ok(Plan::Attack(combat::prepare_unit_attack(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *attacker,
                *mode,
                *plot,
            )?)),
            CombatOrder::CityStrike { city, target } => Ok(Plan::Strike(strikes::prepare(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                Site::City(*city),
                *target,
            )?)),
            CombatOrder::DistrictStrike { district, target } => Ok(Plan::Strike(strikes::prepare(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                Site::District(*district),
                *target,
            )?)),
            CombatOrder::CondemnHeretic { unit } | CombatOrder::PlunderTradeRoute { unit } => {
                use combat::occupation::Action;
                let action = if matches!(command, CombatOrder::CondemnHeretic { .. }) {
                    Action::Condemn
                } else {
                    Action::Plunder
                };
                action
                    .validate(&self.rules, &self.state, &self.runtime, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Occupation(*unit, action))
            }
            CombatOrder::CoastalRaid { unit, plot } => economy::coastal_raid::prepare(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
                *plot,
            )
            .map(Plan::CoastalRaid)
            .ok_or_else(|| CommandError::Rule("cannot raid this plot".into())),
            CombatOrder::ClanDeal { camp, deal } => {
                deals::prepare(&self.rules, &self.state, actor, *camp, *deal)
                    .map(Plan::Deal)
                    .ok_or_else(|| CommandError::Rule("unavailable clan deal".into()))
            }
            CombatOrder::RaidClan { unit } | CombatOrder::DisperseClan { unit } => {
                interaction::prepare(
                    &self.rules,
                    &self.state,
                    actor,
                    *unit,
                    matches!(command, CombatOrder::RaidClan { .. }),
                )
                .map(Plan::Clan)
                .ok_or_else(|| CommandError::Rule("cannot perform clan action".into()))
            }
            CombatOrder::PillageRoute { unit } => {
                economy::routes::pillage(&self.rules, &self.state, actor, *unit)
                    .map(Plan::PillageRoute)
                    .map_err(|e| CommandError::Rule(e.into()))
            }
            CombatOrder::Pillage { unit } => {
                let pp = economy::actions::prepare_pillage(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Pillage(pp))
            }
        }
    }

    pub(in crate::engine) fn apply_combat(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<GameEvent>,
    ) {
        match plan {
            Plan::HoldAttack(unit, order) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if matches!(
                    order,
                    c6_state::StandingOrder::HeldAirAttack {
                        resume_patrol: true,
                        ..
                    }
                ) {
                    world.suspend_patrol(unit);
                }
                world.edit_unit(unit, |u| u.standing_order = order);
            }
            Plan::Attack(atk_plan) => {
                let outcome: CombatOutcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    combat::apply_unit_attack(&self.rules, &mut world, &self.runtime, atk_plan)
                };
                events.push(GameEvent::CombatResolved {
                    attacker: atk_plan.attacker,
                    target_plot: atk_plan.target_plot,
                    defender_damage: outcome.defender_damage,
                    wall_damage: outcome.wall_damage,
                    attacker_damage: outcome.attacker_damage,
                    defender_killed: outcome.defender_killed,
                    attacker_killed: outcome.attacker_killed,
                    city_captured: outcome.city_captured,
                });
                if outcome.claimed_village {
                    events.push(GameEvent::VillageClaimed {
                        player: actor,
                        plot: atk_plan.target_plot,
                    });
                }
                if let combat::CombatTarget::City(city) = atk_plan.target
                    && self.state.cities().get(city).is_none()
                {
                    events.push(GameEvent::CaptureResolved {
                        city,
                        disposition: crate::CaptureDisposition::Raze,
                        owner: None,
                    });
                }
            }
            Plan::Strike(plan) => {
                let target_plot = self.state.units().get(plan.target).unwrap().plot;
                let mut world = self.state.world_mut(&mut self.deltas);
                let outcome = strikes::apply(&self.rules, &mut world, &self.runtime, plan);
                events.push(GameEvent::CombatResolved {
                    attacker: UnitId::NONE,
                    target_plot,
                    defender_damage: outcome.defender_damage,
                    wall_damage: outcome.wall_damage,
                    attacker_damage: 0,
                    defender_killed: outcome.defender_killed,
                    attacker_killed: false,
                    city_captured: None,
                });
            }
            Plan::Occupation(id, action) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                action.apply(&self.rules, &mut world, &self.runtime, actor, id, events);
            }
            Plan::CoastalRaid(plan) => {
                plan.apply(&self.rules, &mut self.state.world_mut(&mut self.deltas))
            }
            Plan::Deal(plan) => {
                plan.apply(&self.rules, &mut self.state.world_mut(&mut self.deltas))
            }
            Plan::Clan(plan) => {
                plan.apply(&self.rules, &mut self.state.world_mut(&mut self.deltas))
            }
            Plan::PillageRoute(plan) => {
                plan.apply(&self.rules, &mut self.state.world_mut(&mut self.deltas))
            }
            Plan::Pillage(pp) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::actions::apply_pillage(&self.rules, &mut world, actor, pp);
            }
        }
    }
}
