//! The DLL runs scouts and recruiting inside the barbarian AI, without issuing
//! player operations. Use its requests for troops to time the first muster.
use super::{Check, Game, seat};
use c6_core::{TribeId, UnitId};
use c6_sim::{Command, RaidOrder};

impl Game {
    pub(super) fn barbarian_orders(&mut self, camps: &serde_json::Value) -> Check<()> {
        let actor = seat(63);
        for i in 0..self.sim.state().tribes().len() {
            let t = &self.sim.state().tribes()[i];
            if !t.alive {
                continue;
            }
            if t.report.is_some() {
                let cmd = Command::Raid(RaidOrder::DeliverScoutReport { scout: t.scout });
                if self.sim.validate(actor, &cmd).is_ok() {
                    self.issue(actor, cmd)?;
                }
            }
            // These decisions are internal to the Windows controller.
            // Advance only when the simulated force has actually reached
            // the target or rallied back at its own camp.
            let tribe = TribeId::new(i as u32);
            if self.sim.state().tribes()[i].expedition.is_some() {
                for order in [
                    RaidOrder::ReturnRaid { tribe },
                    RaidOrder::AdvanceExpedition { tribe },
                ] {
                    let cmd = Command::Raid(order);
                    if self.sim.validate(actor, &cmd).is_ok() {
                        self.issue(actor, cmd)?;
                        break;
                    }
                }
            }
            let s = self.sim.state();
            let t = &s.tribes()[i];
            let Some(target) = t.raid_target(s.turn()) else {
                continue;
            };
            let p = s.players().get(actor).unwrap();
            let assault = t.assembling_assault(s.turn());
            let force = t.name.kind.force(target.difficulty, !assault).available(
                self.sim.rules(),
                p.techs,
                p.civics,
            );
            // Same selection as npc::raids. Prefer healthy units, preserving
            // the first candidate on ties. A scout reporting today is busy.
            let mut slots: [Vec<(UnitId, i16)>; 4] = Default::default();
            for &uid in &p.units {
                let u = s.units().get(uid).unwrap();
                if u.tribe != Some(tribe)
                    || u.hp <= 0
                    || u.acted_this_turn
                    || (uid == t.scout && (t.report.is_some() || t.last_delivery == Some(s.turn())))
                    || s.barbarian_captures()
                        .iter()
                        .any(|e| e.blocks_recruitment(uid, assault))
                {
                    continue;
                }
                let Some(j) = force.slot(self.sim.rules().unit(u.kind).recruit_tags) else {
                    continue;
                };
                let row = &mut slots[j];
                if row.len() < usize::from(force.slots[j].1) {
                    row.push((uid, u.hp));
                } else if let Some(old) = row.iter_mut().find(|(_, hp)| *hp < u.hp) {
                    *old = (uid, u.hp);
                }
            }
            // A raid and its first request for troops are distinct AI
            // decisions. A courier can report today and recruitment can
            // start later. Never copy unit counts, timers or spawn points.
            let first = t
                .muster
                .is_some_and(|m| t.last_recruit.is_none_or(|last| last < m.started));
            if first
                && slots
                    .iter()
                    .zip(force.slots)
                    .any(|(row, (_, n))| row.len() < usize::from(n))
                && !camps.as_array().is_some_and(|orders| {
                    orders.iter().any(|o| {
                        // A previous request can survive the entire raid.
                        // At (33,15) the stale request remains unchanged
                        // until the new force is ordered on Standard turn 27.
                        super::plot(o) == t.camp
                            && !self
                                .previous_camps
                                .as_array()
                                .is_some_and(|old| old.contains(o))
                    })
                })
            {
                continue;
            }
            let recruits = slots.into_iter().flatten().map(|(uid, _)| uid).collect();
            self.issue(
                actor,
                Command::Raid(RaidOrder::MusterRaid { tribe, recruits }),
            )?;
        }
        Ok(())
    }
}
