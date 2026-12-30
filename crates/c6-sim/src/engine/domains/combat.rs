use crate::combat::strikes;
use crate::combat::strikes::Site;
use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, GameEvent};
use crate::state::StandingOrder;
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

impl Dispatch<'_> {
    pub(in crate::engine) fn combat(self, command: &CombatOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        use CombatOrder::*;
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        let (site, target) = match *command {
            RangeAttack { attacker, plot } | AirAttack { attacker, plot } => {
                let air = matches!(command, AirAttack { .. });
                let plan = combat::plot_order(sim.world(), actor, attacker, plot, air)?;
                return self.edit(|w, events| match plan {
                    Some(plan) => plan.resolve(w, actor, events),
                    None => w.hold_shot(attacker, plot, air),
                });
            }
            PriorityTarget { attacker, plot } => {
                let plan = combat::prepare_priority_target(sim.world(), actor, attacker, plot)?;
                return self.edit(|w, events| plan.resolve(w, actor, events));
            }
            Attack {
                attacker,
                mode,
                plot,
            } => {
                let plan = combat::prepare_unit_attack(sim.world(), actor, attacker, mode, plot)?;
                return self.edit(|w, events| plan.resolve(w, actor, events));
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
                action.validate(sim.world(), actor, unit)?;
                return self.edit(|w, events| action.apply(w, actor, unit, events));
            }
            CoastalRaid { unit, plot } => {
                let plan = economy::coastal_raid::prepare(sim.world(), actor, unit, plot)
                    .ok_or("cannot raid this plot")?;
                return self.edit(|w, _| plan.apply(w));
            }
            ClanDeal { camp, deal } => {
                let plan =
                    deals::prepare(r, s, actor, camp, deal).ok_or("unavailable clan deal")?;
                return self.edit(|w, _| plan.apply(w));
            }
            RaidClan { unit } | DisperseClan { unit } => {
                let plan =
                    interaction::prepare(r, s, actor, unit, matches!(command, RaidClan { .. }))
                        .ok_or("cannot perform clan action")?;
                return self.edit(|w, _| plan.apply(w));
            }
            PillageRoute { unit } => {
                let plan = economy::routes::pillage(r, s, actor, unit)?;
                return self.edit(|w, _| plan.apply(w));
            }
            Pillage { unit } => {
                let plan = economy::actions::prepare_pillage(r, s, actor, unit)?;
                return self.edit(|w, _| {
                    economy::actions::apply_pillage(w, actor, plan);
                });
            }
        };
        let plan = strikes::prepare(sim.world(), actor, site, target)?;
        self.edit(|w, events| {
            let target_plot = w.state().units().get(plan.target).unwrap().plot;

            let outcome = strikes::apply(w, plan);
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
}
impl crate::WorldMut<'_> {
    pub(in crate::engine) fn hold_shot(&mut self, unit: UnitId, plot: PlotId, air: bool) {
        let resume_patrol = air
            && self
                .state()
                .flight(unit)
                .is_some_and(|f| f.patrol.is_some());
        if resume_patrol {
            self.suspend_patrol(unit);
        }
        self.edit_unit(unit, |u| {
            u.standing_order = if air {
                StandingOrder::HeldAirAttack {
                    plot,
                    resume_patrol,
                }
            } else {
                StandingOrder::HeldRangeAttack { plot }
            }
        });
    }
}

impl combat::AttackPlan {
    pub(in crate::engine) fn resolve(
        self,
        w: &mut crate::WorldMut<'_>,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) {
        let outcome = combat::apply_unit_attack(w, self);
        events.push(GameEvent::CombatResolved {
            attacker: self.attacker,
            target_plot: self.target_plot,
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
                plot: self.target_plot,
            });
        }
        if let combat::CombatTarget::City(city) = self.target
            && w.state().cities().get(city).is_none()
        {
            events.push(GameEvent::CaptureResolved {
                city,
                disposition: crate::CaptureDisposition::Raze,
                owner: None,
            });
        }
    }
}
