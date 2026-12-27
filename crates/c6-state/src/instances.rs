//! Local unit slots are independent of stable simulation IDs. XP2 walks
//! occupied slots in increasing order and reuses the last vacancy first.
use crate::Player;
use c6_core::UnitId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitInstance {
    Unit(UnitId),
    Spy(u16),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Instances {
    slots: Vec<Option<UnitInstance>>,
    vacancies: Vec<usize>,
    away: Vec<u16>,
}

impl Instances {
    fn add(&mut self, member: UnitInstance) {
        if let Some(index) = self.vacancies.pop() {
            self.slots[index] = Some(member);
        } else {
            self.slots.push(Some(member));
        }
    }

    fn remove(&mut self, member: UnitInstance) {
        let index = self
            .slots
            .iter()
            .position(|&entry| entry == Some(member))
            .unwrap();
        self.slots[index] = None;
        self.vacancies.push(index);
    }
}

impl Player {
    pub(crate) fn attach_unit(&mut self, id: UnitId) {
        self.units.push(id);
        self.instances.add(UnitInstance::Unit(id));
    }

    pub(crate) fn detach_unit(&mut self, id: UnitId) {
        self.units.retain(|&uid| uid != id);
        self.instances.remove(UnitInstance::Unit(id));
    }

    /// The slot number is a cursor for passes whose callbacks can change
    /// ownership or create units. Re-read the remaining slots after a callback.
    pub fn next_unit_instance(&self, start: usize) -> Option<(usize, UnitInstance)> {
        self.instances
            .slots
            .iter()
            .enumerate()
            .skip(start)
            .find_map(|(i, &member)| Some((i, member?)))
    }

    pub fn unit_instances(&self) -> impl Iterator<Item = UnitInstance> + '_ {
        self.instances.slots.iter().flatten().copied()
    }

    /// Travel and capture remove the unit. Return creates a fresh instance
    /// in departure order while keeping the player's stable roster index.
    pub fn off_map_spies(&self) -> &[u16] {
        &self.instances.away
    }

    pub(crate) fn sync_spy_instances(&mut self) {
        let spies = &self.espionage.spies;
        let slots = &mut self.instances;
        slots.away.retain(|&i| {
            spies
                .get(i as usize)
                .is_some_and(|s| s.is_some_and(|a| !a.on_map()))
        });
        for (index, entry) in slots.slots.iter_mut().enumerate() {
            if let Some(UnitInstance::Spy(i)) = *entry
                && !spies
                    .get(i as usize)
                    .is_some_and(|s| s.is_some_and(|a| a.on_map()))
            {
                *entry = None;
                slots.vacancies.push(index);
            }
        }
        for (index, spy) in spies.iter().enumerate() {
            let Some(spy) = spy else { continue };
            let i = u16::try_from(index).expect("spy roster index");
            if spy.on_map() {
                let member = UnitInstance::Spy(i);
                if !slots.slots.contains(&Some(member)) {
                    slots.add(member);
                }
            } else if !slots.away.contains(&i) {
                slots.away.push(i);
            }
        }
    }
}
