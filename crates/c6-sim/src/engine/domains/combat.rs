use crate::combat::strikes;
use crate::combat::strikes::Site;
use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, GameEvent};
use crate::world::barbarians::{deals, interaction};
use crate::{combat, economy};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::AttackMode;
use crate::state::StandingOrder;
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

impl Dispatch<'_> {
    pub(in crate::engine) fn combat(
        self,
        actor: PlayerId,
        command: &CombatOrder,
    ) -> Result<(), CommandError> {
        use CombatOrder::*;
        let sim = self.sim();
        let (r, s, rt) = (sim.rules(), &sim.state, &sim.runtime);
        let (site, target) = match *command {
            RangeAttack { attacker, plot } | AirAttack { attacker, plot } => {
                return self
                    .shot(actor, attacker, plot, matches!(command, AirAttack { .. }))
                    .map(|_| ());
            }
            PriorityTarget { attacker, plot } => {
                let plan = combat::prepare_priority_target(r, s, rt, actor, attacker, plot)?;
                return self.attack(actor, plan);
            }
            Attack {
                attacker,
                mode,
                plot,
            } => {
                let plan = combat::prepare_unit_attack(r, s, rt, actor, attacker, mode, plot)?;
                return self.attack(actor, plan);
            }
            CityStrike { city, target } => (Site::City(city), target),
            DistrictStrike { district, target } => (Site::District(district), target),
            CondemnHeretic { unit } | PlunderTradeRoute { unit } => {
                use combat::occupation::Action;
                let action = if matches!(command, CondemnHeretic { .. }) {
                    Action::Condemn
                } else {
                    Action::Plunder
                };
                action.validate(r, s, rt, actor, unit)?;
                return self.edit(|r, w, events| action.apply(r, w, actor, unit, events));
            }
            CoastalRaid { unit, plot } => {
                let plan = economy::coastal_raid::prepare(r, s, rt, actor, unit, plot)
                    .ok_or("cannot raid this plot")?;
                return self.edit(|r, w, _| plan.apply(r, w));
            }
            ClanDeal { camp, deal } => {
                let plan =
                    deals::prepare(r, s, actor, camp, deal).ok_or("unavailable clan deal")?;
                return self.edit(|r, w, _| plan.apply(r, w));
            }
            RaidClan { unit } | DisperseClan { unit } => {
                let plan =
                    interaction::prepare(r, s, actor, unit, matches!(command, RaidClan { .. }))
                        .ok_or("cannot perform clan action")?;
                return self.edit(|r, w, _| plan.apply(r, w));
            }
            PillageRoute { unit } => {
                let plan = economy::routes::pillage(r, s, actor, unit)?;
                return self.edit(|r, w, _| plan.apply(r, w));
            }
            Pillage { unit } => {
                let plan = economy::actions::prepare_pillage(r, s, actor, unit)?;
                return self.edit(|r, w, _| {
                    economy::actions::apply_pillage(r, w, actor, plan);
                });
            }
        };
        let plan = strikes::prepare(r, s, rt, actor, site, target)?;
        self.edit(|r, w, events| {
            let target_plot = w.state().units().get(plan.target).unwrap().plot;

            let outcome = strikes::apply(r, w, plan);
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
        })
    }

    /// Returns whether the shot fired immediately. Only a fired shot restores patrol.
    pub(in crate::engine) fn shot(
        self,
        actor: PlayerId,
        unit: UnitId,
        plot: PlotId,
        air: bool,
    ) -> Result<bool, CommandError> {
        let sim = self.sim();
        if let Some(plan) =
            combat::plot_order(&sim.rules, &sim.state, &sim.runtime, actor, unit, plot, air)?
        {
            self.attack(actor, plan)?;
            return Ok(true);
        }
        let resume_patrol = air && sim.state.flight(unit).is_some_and(|f| f.patrol.is_some());
        self.edit(|_, w, _| {
            if resume_patrol {
                w.suspend_patrol(unit);
            }
            w.edit_unit(unit, |u| {
                u.standing_order = if air {
                    StandingOrder::HeldAirAttack {
                        plot,
                        resume_patrol,
                    }
                } else {
                    StandingOrder::HeldRangeAttack { plot }
                }
            });
        })?;
        Ok(false)
    }

    fn attack(self, actor: PlayerId, atk_plan: combat::AttackPlan) -> Result<(), CommandError> {
        self.edit(|r, w, events| {
            let outcome = combat::apply_unit_attack(r, w, atk_plan);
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
                && w.state().cities().get(city).is_none()
            {
                events.push(GameEvent::CaptureResolved {
                    city,
                    disposition: crate::CaptureDisposition::Raze,
                    owner: None,
                });
            }
        })
    }
}
