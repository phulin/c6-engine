use super::*;
use c6_ai::npc::schedule::Job;
use c6_sim::RaidOrder::*;
use c6_view::PlayerView;

impl Run {
    pub(super) fn finish_raids(&mut self, actor: PlayerId) -> Result<()> {
        // Enter Formation proves the escort ran in the capture pass.
        // Change Target then fails without a backup. Unvisited trees
        // keep their slot even if the guard dies before the next pass.
        for event in self.sim.state().barbarian_captures().to_vec() {
            if event.destination.is_some() {
                continue;
            }
            let s = self.sim.state();
            if s.escort_group(event.captor)
                .members()
                .any(|id| id == event.civilian)
            {
                self.issue(
                    actor,
                    Command::Raid(EndEscort {
                        captor: event.captor,
                        civilian: event.civilian,
                    }),
                )?;
            }
        }
        // Patrols can also trigger reports after the priority pass. Reserve
        // their slots before any casualty during the intervening turns.
        let view = PlayerView::from_simulator(&self.sim, actor).unwrap();
        self.schedule.sync(&view, &mut Vec::new(), &mut None);
        Ok(())
    }

    // The Windows stream carries unit requests but no behavior tree
    // notifications. Resolve those from our own state, in NPC slot order.
    pub(super) fn raids(&mut self, actor: PlayerId) -> Result<()> {
        let mut live = Vec::new();
        let mut cursor = 0;
        let mut assaults = true;
        loop {
            let view = PlayerView::from_simulator(&self.sim, actor).unwrap();
            self.schedule.sync(&view, &mut live, &mut None);
            let job = live
                .iter()
                .copied()
                .find(|&job| job.assault() == assaults && self.schedule.slot(job) >= cursor);
            let Some(job) = job else {
                self.schedule.finish(&live, assaults);
                if !assaults {
                    return Ok(());
                }
                assaults = false;
                cursor = 0;
                continue;
            };
            cursor = self.schedule.slot(job) + 1;
            let s = self.sim.state();
            match job {
                Job::Escort(event) => {
                    let cmd = Command::Raid(EndEscort {
                        captor: event.captor,
                        civilian: event.civilian,
                    });
                    if self.sim.validate(actor, &cmd).is_ok() {
                        self.issue(actor, cmd)?;
                    }
                }
                Job::Report(tribe, scout, _) => {
                    let t = &s.tribes()[tribe.index()];
                    let mut q = c6_sim::movement::SpatialQueries::new(s, actor);
                    // A new MoveUnitNode checks the exact camp with moves
                    // remaining. Only a returning courier may use the ring.
                    let order = if q.blocked_scout_report(scout).is_some() {
                        AbandonScoutReport { scout }
                    } else if (t.returning
                        || s.units().get(scout).is_some_and(|u| u.plot == t.camp)
                        || q.planner_can_reach(scout, t.camp, 1, 0, true))
                        && self
                            .sim
                            .validate(actor, &Command::Raid(DeliverScoutReport { scout }))
                            .is_ok()
                    {
                        DeliverScoutReport { scout }
                    } else if !t.returning {
                        ReturnScout { scout }
                    } else {
                        continue;
                    };
                    self.issue(actor, Command::Raid(order))?;
                }
                Job::Expedition(tribe, ..) => {
                    if s.tribes()[tribe.index()].raid_target(s.turn()).is_some() {
                        let recruits = c6_sim::world::raid_bids(s, actor, tribe);
                        self.issue(actor, Command::Raid(MusterRaid { tribe, recruits }))?;
                    }
                    if self.sim.state().tribes()[tribe.index()]
                        .expedition
                        .is_some()
                    {
                        for order in [AdvanceExpedition { tribe }, ReturnRaid { tribe }] {
                            let cmd = Command::Raid(order);
                            if self.sim.validate(actor, &cmd).is_ok() {
                                self.issue(actor, cmd)?;
                            }
                        }
                    }
                }
            }
        }
    }
}
