//! Equal-priority behavior trees run in physical slot order. Removing a
//! tree returns its slot to the head of the free list. The roster and phase
//! stay in the player view, so a saved slot never grants control of a unit.
use c6_core::{CityId, TribeId, UnitId};
use c6_sim::state::game::BarbarianCapture;
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    Report(TribeId, UnitId, u64),
    Expedition(TribeId, CityId, bool, Option<u64>),
    Escort(BarbarianCapture),
}

impl Job {
    pub fn assault(self) -> bool {
        matches!(self, Self::Expedition(_, _, true, _))
    }

    pub fn army(self) -> Option<TribeId> {
        match self {
            Self::Expedition(id, ..) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    slots: Vec<Option<Job>>,
    free: Vec<usize>,
    last_report: u64,
}

impl Schedule {
    pub fn slot(&self, job: Job) -> usize {
        self.slots.iter().position(|s| *s == Some(job)).unwrap()
    }
    pub fn assign(&mut self, job: Job) {
        if self.slots.contains(&Some(job)) {
            return;
        }
        match self.free.pop() {
            Some(i) => self.slots[i] = Some(job),
            None => self.slots.push(Some(job)),
        }
    }

    pub fn sync(&mut self, v: &PlayerView<'_>, live: &mut Vec<Job>, active: &mut Option<Job>) {
        live.clear();
        // Triggered trees already exist before OnTurnActivate visits
        // tribes. Recover them first when attaching to a running game.
        for (id, t) in v.own_tribes() {
            if t.report.is_some()
                && (t.report_sequence > self.last_report
                    || v.own_unit(t.scout).is_some_and(|u| u.tribe == Some(id)))
            {
                live.push(Job::Report(id, t.scout, t.report_sequence));
            }
            if let Some((city, assault)) = t
                .expedition
                .as_ref()
                .map(|e| (e.target.city, e.assault))
                .or_else(|| t.muster.map(|m| (m.target.city, m.assault)))
            {
                let job = Job::Expedition(id, city, assault, Some(t.expedition_sequence));
                // A proposed muster only acquires its sequence when the
                // simulation accepts it. Keep the original controller slot.
                let proposed = Some(Job::Expedition(id, city, assault, None));
                if let Some(slot) = self.slots.iter_mut().find(|s| **s == proposed) {
                    *slot = Some(job);
                    if *active == proposed {
                        *active = Some(job);
                    }
                }
                live.push(job);
            }
        }
        for event in v.own_barbarian_captures() {
            let job = Job::Escort(event);
            // Choosing a backup camp changes the objective, not the tree.
            if let Some(slot) = self.slots.iter_mut().find(
                |slot| matches!(slot, Some(Job::Escort(old)) if old.sequence == event.sequence),
            ) {
                *slot = Some(job);
            }
            live.push(job);
        }
        // A patrol may have discovered a site after a later-founded
        // camp reported one. Recover the original trigger order, including
        // captures from the intervening major activations.
        live.sort_by_key(|job| match *job {
            Job::Report(_, _, n) => n,
            Job::Expedition(_, _, _, n) => n.unwrap(),
            Job::Escort(event) => event.sequence,
        });
        let before = live.len();
        for (id, t) in v.own_tribes() {
            if t.muster.is_none()
                && let Some(target) = t.raid_target(v.turn())
            {
                live.push(Job::Expedition(
                    id,
                    target.city,
                    t.assembling_assault(v.turn()),
                    None,
                ));
            }
        }
        live[before..].sort_by_key(|job| job.army());
        // Notify Owner can start a raid during a report. Allocate it
        // before CheckForDestroy releases the reporting tree.
        for &job in live.iter() {
            self.assign(job);
            if let Job::Report(_, _, sequence) = job {
                self.last_report = self.last_report.max(sequence);
            }
        }
        // A courier can die in the same combat that created the report.
        // Reserve its slot in trigger order until the destruction pass.
        live.retain(|job| !matches!(*job, Job::Report(_, scout, _) if scout.is_none()));
        live.sort_by_key(|job| {
            (
                !job.assault(),
                self.slots.iter().position(|slot| *slot == Some(*job)),
            )
        });
    }

    // Manager::DoTurn checks for destruction after visiting every tree
    // at this priority. An earlier completion cannot free its index for
    // a later Notify Owner during the same pass.
    pub fn finish(&mut self, live: &[Job], assault: bool) {
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.is_some_and(|job| job.assault() == assault && !live.contains(&job)) {
                *slot = None;
                self.free.push(i);
            }
        }
    }
}
