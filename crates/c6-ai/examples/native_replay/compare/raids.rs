use super::*;
use c6_ai::npc::schedule::Job;
use c6_sim::RaidOrder::*;
use c6_view::PlayerView;

impl Run {
    // XP2 recycles slots after executing the behavior tree requests
    // (caller 5400e8). A capture during execution allocates its escort
    // while the returning raid still owns its slot.
    pub(super) fn close_raid_pass(&mut self) -> Result<()> {
        let mut live = self.running_raids.take().unwrap();
        // Roster losses during movement are evaluated on the next pass.
        for event in self.sim.state().barbarian_captures().to_vec() {
            let escort = Job::Escort(event);
            if !live.contains(&escort) {
                self.schedule.assign(escort);
                live.push(escort);
            }
            // Enter Formation proves the escort ran in the capture pass.
            // Change Target then fails without a backup. Unvisited trees
            // keep their slot even if the guard dies before the next pass.
            let s = self.sim.state();
            if event.destination.is_none()
                && s.escort_group(event.captor)
                    .members()
                    .any(|id| id == event.civilian)
            {
                self.issue(
                    seat(63),
                    Command::Raid(EndEscort {
                        captor: event.captor,
                        civilian: event.civilian,
                    }),
                )?;
                live.retain(|&job| job != escort);
            }
        }
        self.schedule.finish(&live, false);
        Ok(())
    }

    pub(super) fn finish_raids(&mut self, actor: PlayerId) {
        // Patrols can also trigger reports after the priority pass. Reserve
        // their slots before any casualty during the intervening turns.
        let view = PlayerView::from_simulator(&self.sim, actor).unwrap();
        self.schedule.sync(&view, &mut Vec::new(), &mut None);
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
                if !assaults {
                    self.running_raids = Some(live);
                    return Ok(());
                }
                self.schedule.finish(&live, true);
                assaults = false;
                cursor = 0;
                continue;
            };
            cursor = self.schedule.slot(job) + 1;
            let s = self.sim.state();
            match job {
                Job::Escort(event) => {
                    // A separated guard first moves to the captive. Keep
                    // both assigned until MakeFormation executes, even if
                    // ChangeTarget will fail for lack of a backup camp.
                    if event.destination.is_none()
                        && let (Some(g), Some(c)) =
                            (s.units().get(event.captor), s.units().get(event.civilian))
                        && g.plot != c.plot
                        && g.escort.is_none()
                        && view.can_queue_move_to(g.id, c.plot)
                    {
                        continue;
                    }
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
