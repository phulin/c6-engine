//! The DLL runs scouts and recruiting inside the barbarian AI, without issuing
//! player operations. Use its requests for troops to time the first muster.
use super::{Check, Game, plot, seat};
use c6_core::{PlotId, TribeId, UnitId};
use c6_sim::{Command, RaidOrder};
use serde_json::Value;
use std::collections::{BTreeSet, VecDeque};

// game.py attaches camp requests to deactivation. Read one barbarian
// activation ahead so the existing first-muster decision can run before
// the troops move (Standard 103440 and 103587). Keep all orders in place.
pub(super) fn camp_orders(mut rows: impl Iterator<Item = Value>) -> impl Iterator<Item = Value> {
    let mut buffered = VecDeque::new();
    std::iter::from_fn(move || {
        if let Some(row) = buffered.pop_front() {
            return Some(row);
        }
        let mut row = rows.next()?;
        if row["name"] == "activate" && row["owner"] == 63 {
            for next in rows.by_ref() {
                let end = next["name"] == "deactivate" || next["kind"] == "frame";
                if next["name"] == "deactivate" && next["owner"] == 63 {
                    row["camps"] = next["camps"].clone();
                }
                buffered.push_back(next);
                if end {
                    break;
                }
            }
        }
        Some(row)
    })
}

// An unchanged request can survive an entire raid (Standard turn 27).
// Only the camp locations with new orders inform the controller.
pub(super) fn new_musters(previous: &Value, current: &Value) -> BTreeSet<PlotId> {
    current
        .as_array()
        .into_iter()
        .flatten()
        .filter(|camp| !previous.as_array().is_some_and(|old| old.contains(camp)))
        .map(plot)
        .collect()
}

impl Game {
    pub(super) fn barbarian_orders(&mut self) -> Check<()> {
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
                && !self.new_musters.contains(&t.camp)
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

#[test]
fn first_muster_sees_changed_camps_before_unit_actions() {
    use serde_json::json;
    let prior = json!([
        {"x":1,"y":2,"requests":["CLASS_MELEE"]},
        {"x":3,"y":4,"requests":["CLASS_MELEE"]}
    ]);
    let rows = [
        json!({"name":"activate","owner":63}),
        json!({"name":"unit_operation","owner":63}),
        json!({"name":"deactivate","owner":63,"camps":[
            prior[0], {"x":3,"y":4,"requests":["CLASS_RANGED"]}
        ]}),
        json!({"kind":"frame"}),
    ];
    let buffered: Vec<_> = camp_orders(rows.iter().cloned()).collect();
    assert_eq!(
        new_musters(&prior, &buffered[0]["camps"]),
        BTreeSet::from([plot(&prior[1])])
    );
    assert_eq!(buffered[1..], rows[1..]);
}
