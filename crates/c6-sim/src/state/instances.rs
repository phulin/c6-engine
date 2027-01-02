//! Stable entity IDs and local unit slots have different lifetimes. Delayed
//! death removes the entity immediately, but the owner's slot stays occupied
//! until the end-of-round pass reaches it. Reuse the last vacancy first.
use crate::state::{City, GameState, Player};
use c6_core::PlotId;
use c6_core::{CityId, DistrictId, PlayerId, UnitId, UnitKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitInstance {
    Unit(UnitId),
    Spy(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Slot {
    Live(UnitInstance),
    // Treasury::DisbandUnit still sees the type and promotions on a
    // subsequent scan, even though this unit has already lost its cargo.
    Delayed {
        kind: UnitKind,
        promotions: u32,
        exempt: bool,
        hp: i16,
        rank: c6_rules::MilitaryFormation,
        embarked: bool,
    },
    DepartedSpy(u32),
    Vacant,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct Instances {
    slots: Vec<Slot>,
    vacancies: Vec<usize>,
    away: Vec<u16>,
    // Each city allocation advances the owner's serial, including acquisitions.
    city_serial: u16,
    cities: Vec<(CityId, u16)>,
    vacant_cities: Vec<usize>,
    districts: Vec<DistrictSlot>,
    vacant_districts: Vec<usize>,
}

// SetWonderType creates a complete internal district when a wonder is
// placed. It shares the owner's recycled slots but has no public DistrictId.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum DistrictSlot {
    Regular(DistrictId),
    Wonder(PlotId),
    Vacant,
}

impl Instances {
    fn add(&mut self, member: UnitInstance) {
        if let Some(index) = self.vacancies.pop() {
            self.slots[index] = Slot::Live(member);
        } else {
            self.slots.push(Slot::Live(member));
        }
    }

    fn release(&mut self, index: usize) {
        self.slots[index] = Slot::Vacant;
        self.vacancies.push(index);
    }
}

/// Transient cursor for Units::DoEndTurn. Only vacancies collected before
/// visiting the current unit are released at the end of this pass. Fatal
/// radiation on that unit therefore reserves its slot for another round.
pub struct UnitTurnEnd {
    pub(in crate::state) owner: PlayerId,
    cursor: usize,
    collected: Vec<usize>,
}

impl UnitTurnEnd {
    pub fn next_instance(&mut self, state: &GameState) -> Option<UnitInstance> {
        let slots = &state.players().get(self.owner)?.instances.slots;
        while let Some(&slot) = slots.get(self.cursor) {
            let index = self.cursor;
            self.cursor += 1;
            match slot {
                Slot::Live(member) => return Some(member),
                Slot::Delayed { .. } | Slot::DepartedSpy(_) => self.collected.push(index),
                _ => {}
            }
        }
        None
    }

    pub(in crate::state) fn finish(self, player: &mut Player) -> bool {
        if self.collected.is_empty() {
            return false;
        }
        for i in self.collected {
            if matches!(
                player.instances.slots[i],
                Slot::Delayed { .. } | Slot::DepartedSpy(_)
            ) {
                player.instances.release(i);
            }
        }
        true
    }
}

impl Player {
    /// Player::Cities recycles the last released slot independently of districts.
    /// The dense public list retains acquisition order.
    pub fn cities_in_slot_order(&self) -> impl Iterator<Item = CityId> + '_ {
        self.instances
            .cities
            .iter()
            .filter_map(|&(id, _)| id.is_some().then_some(id))
    }

    /// Re-read the next slot after callbacks that can found or remove cities.
    pub(crate) fn next_city(&self, cursor: &mut usize) -> Option<CityId> {
        while let Some(&(city, _)) = self.instances.cities.get(*cursor) {
            *cursor += 1;
            if city.is_some() {
                return Some(city);
            }
        }
        None
    }

    /// Local allocation serial and recycled slot, in XP2 city ID order.
    pub fn local_city_id(&self, city: CityId) -> Option<(u16, usize)> {
        if city.is_none() {
            return None;
        }
        self.instances
            .cities
            .iter()
            .enumerate()
            .find_map(|(slot, &(id, serial))| (id == city).then_some((serial, slot)))
    }

    /// XP2's city ID omits the owner. Only compare across players for
    /// mechanics that explicitly use GetID instead of GetComponentID.
    pub fn city_with_same_local_id(&self, owner: &Player, city: CityId) -> Option<CityId> {
        let (serial, slot) = owner.local_city_id(city)?;
        let &(candidate, other_serial) = self.instances.cities.get(slot)?;
        (candidate.is_some() && serial == other_serial).then_some(candidate)
    }

    pub(in crate::state) fn attach_city(&mut self, id: CityId) {
        self.cities.push(id);
        let list = &mut self.instances;
        list.city_serial = list.city_serial.wrapping_add(1);
        let entry = (id, list.city_serial);
        if let Some(i) = list.vacant_cities.pop() {
            list.cities[i] = entry;
        } else {
            list.cities.push(entry);
        }
    }

    pub(in crate::state) fn detach_city(&mut self, id: CityId) {
        self.cities.retain(|&cid| cid != id);
        self.refresh_specialties(id);
        self.policy_adjacencies.retain(|&(city, _, _)| city != id);
        let list = &mut self.instances;
        let i = list
            .cities
            .iter()
            .position(|&(c, _)| c == id)
            .expect("owned city");
        list.cities[i] = (CityId::NONE, 0);
        list.vacant_cities.push(i);
    }

    /// Player::Districts owns a separate list. Transferred sites get new
    /// local slots even when the simulator retains their global IDs.
    pub fn districts_in_slot_order(&self) -> impl Iterator<Item = DistrictId> + '_ {
        self.instances
            .districts
            .iter()
            .filter_map(|slot| match *slot {
                DistrictSlot::Regular(id) => Some(id),
                _ => None,
            })
    }

    /// GetList includes the internal district created when a wonder is placed.
    pub(crate) fn district_plots<'a>(
        &'a self,
        state: &'a GameState,
    ) -> impl Iterator<Item = PlotId> + 'a {
        self.instances
            .districts
            .iter()
            .filter_map(|slot| match *slot {
                DistrictSlot::Regular(id) => Some(state.districts().get(id)?.plot),
                DistrictSlot::Wonder(plot) => Some(plot),
                DistrictSlot::Vacant => None,
            })
    }

    pub fn district_slot(&self, id: DistrictId) -> Option<usize> {
        self.instances
            .districts
            .iter()
            .position(|&d| d == DistrictSlot::Regular(id))
    }

    fn attach_site(&mut self, site: DistrictSlot) {
        let list = &mut self.instances;
        if let Some(i) = list.vacant_districts.pop() {
            list.districts[i] = site;
        } else {
            list.districts.push(site);
        }
    }

    fn detach_site(&mut self, site: DistrictSlot) {
        let list = &mut self.instances;
        let i = list
            .districts
            .iter()
            .position(|&d| d == site)
            .expect("owned district");
        list.districts[i] = DistrictSlot::Vacant;
        list.vacant_districts.push(i);
    }

    pub(in crate::state) fn attach_district(&mut self, id: DistrictId) {
        self.attach_site(DistrictSlot::Regular(id));
    }

    pub(in crate::state) fn detach_district(&mut self, id: DistrictId) {
        self.detach_site(DistrictSlot::Regular(id));
    }

    pub(in crate::state) fn attach_wonder(&mut self, plot: PlotId) {
        self.attach_site(DistrictSlot::Wonder(plot));
    }

    pub(in crate::state) fn detach_wonder(&mut self, plot: PlotId) {
        self.detach_site(DistrictSlot::Wonder(plot));
    }

    // City::Districts destroys from the back. Transfer restores in
    // placement order, including internal districts between normal ones.
    pub(in crate::state) fn detach_city_sites(&mut self, c: &City) {
        let mut sites = c.districts.iter().enumerate().rev().peekable();
        for &(before, plot) in c.wonder_districts.iter().rev() {
            while let Some((_, &id)) = sites.next_if(|&(n, _)| n >= before) {
                self.detach_district(id);
            }
            self.detach_wonder(plot);
        }
        for (_, &id) in sites {
            self.detach_district(id);
        }
    }

    pub(in crate::state) fn attach_city_sites(&mut self, c: &City) {
        let mut sites = c.districts.iter().enumerate().peekable();
        for &(before, plot) in &c.wonder_districts {
            while let Some((_, &id)) = sites.next_if(|&(n, _)| n < before) {
                self.attach_district(id);
            }
            self.attach_wonder(plot);
        }
        for (_, &id) in sites {
            self.attach_district(id);
        }
    }

    /// A departing spy leaves its promotion count in the old unit slot
    /// until roster cleanup, even if the agent itself was killed.
    pub fn departed_spy_promotions(&self, slot: usize) -> Option<u32> {
        match *self.instances.slots.get(slot)? {
            Slot::DepartedSpy(count) => Some(count),
            _ => None,
        }
    }

    pub fn delayed_unit_at(&self, slot: usize) -> Option<(UnitKind, i16)> {
        match *self.instances.slots.get(slot)? {
            Slot::Delayed { kind, hp, .. } => Some((kind, hp)),
            _ => None,
        }
    }

    /// Units::GetNumUnitsOfType includes removed units until DoEndTurn.
    /// Unlike fuel demand, the type count includes maintenance exemptions.
    pub fn delayed_unit_types(&self) -> impl Iterator<Item = UnitKind> + '_ {
        self.instances.slots.iter().filter_map(|slot| match *slot {
            Slot::Delayed { kind, .. } => Some(kind),
            _ => None,
        })
    }

    /// Units::DoTurnActivate visits delayed slots until the end-turn
    /// sweep, including units lost to bankruptcy during this activation.
    pub fn delayed_fuel_consumers(&self) -> impl Iterator<Item = UnitKind> + '_ {
        self.instances.slots.iter().filter_map(|slot| match *slot {
            Slot::Delayed {
                kind,
                exempt: false,
                ..
            } => Some(kind),
            _ => None,
        })
    }

    /// Stats walks the full roster, including delayed units with remaining
    /// health. A lethal hit contributes nothing, a disband can still count.
    pub fn delayed_forces(
        &self,
    ) -> impl Iterator<Item = (UnitKind, i16, c6_rules::MilitaryFormation, bool)> + '_ {
        self.instances.slots.iter().filter_map(|slot| match *slot {
            Slot::Delayed {
                kind,
                hp,
                rank,
                embarked,
                ..
            } if hp > 0 => Some((kind, hp, rank, embarked)),
            _ => None,
        })
    }

    pub fn unit_turn_end(&self) -> UnitTurnEnd {
        UnitTurnEnd {
            owner: self.id,
            cursor: 0,
            collected: Vec::new(),
        }
    }

    pub(in crate::state) fn attach_unit(&mut self, id: UnitId) {
        self.units.push(id);
        self.instances.add(UnitInstance::Unit(id));
    }

    pub(in crate::state) fn detach_unit(
        &mut self,
        id: UnitId,
        pending: Option<(&crate::state::Unit, bool)>,
    ) {
        self.units.retain(|&uid| uid != id);
        let index = self
            .instances
            .slots
            .iter()
            .position(|&entry| entry == Slot::Live(UnitInstance::Unit(id)))
            .expect("unit has a local slot");
        if let Some((unit, exempt)) = pending {
            self.instances.slots[index] = Slot::Delayed {
                kind: unit.kind,
                promotions: unit.promotions.count(),
                exempt,
                hp: unit.hp,
                rank: unit.formation,
                embarked: unit.embarked,
            };
        } else {
            self.instances.release(index);
        }
    }

    /// The slot number is a cursor for passes whose callbacks can change
    /// ownership or create units. Re-read the remaining slots after a callback.
    pub fn next_unit_instance(&self, start: usize) -> Option<(usize, UnitInstance)> {
        self.instances
            .slots
            .iter()
            .enumerate()
            .skip(start)
            .find_map(|(i, &slot)| {
                if let Slot::Live(member) = slot {
                    Some((i, member))
                } else {
                    None
                }
            })
    }

    pub fn unit_instances(&self) -> impl Iterator<Item = UnitInstance> + '_ {
        self.instances.slots.iter().filter_map(|&slot| match slot {
            Slot::Live(member) => Some(member),
            _ => None,
        })
    }

    pub fn spies_in_slot_order(
        &self,
    ) -> impl Iterator<Item = (u16, &crate::state::espionage::Spy)> + '_ {
        self.unit_instances().filter_map(|member| match member {
            UnitInstance::Spy(i) => Some((i, self.espionage.spies[usize::from(i)].as_ref()?)),
            UnitInstance::Unit(_) => None,
        })
    }

    /// Capture appends the same agent to the jailer's prison and the
    /// owner's off-map queue, so filtering the latter gives prison order.
    pub fn captives_held_by(&self, jailer: PlayerId) -> impl Iterator<Item = u16> + '_ {
        self.off_map_spies().iter().copied().filter(move |&i| {
            self.espionage.spies[usize::from(i)].is_some_and(|s| s.captured_by == Some(jailer))
        })
    }

    pub fn units_in_slot_order(&self) -> impl Iterator<Item = UnitId> + '_ {
        self.unit_instances().filter_map(|member| match member {
            UnitInstance::Unit(id) => Some(id),
            UnitInstance::Spy(_) => None,
        })
    }

    pub fn disband_candidates<'a>(
        &'a self,
        state: &'a GameState,
        spy: Option<UnitKind>,
    ) -> impl Iterator<Item = (Option<UnitInstance>, UnitKind, u32)> + 'a {
        self.instances
            .slots
            .iter()
            .filter_map(move |&slot| match slot {
                Slot::Live(UnitInstance::Unit(id)) => {
                    let u = state.units().get(id)?;
                    Some((Some(UnitInstance::Unit(id)), u.kind, u.promotions.count()))
                }
                Slot::Live(UnitInstance::Spy(i)) => {
                    let agent = self.espionage.spies[i as usize]?;
                    Some((Some(UnitInstance::Spy(i)), spy?, agent.promotions.count()))
                }
                Slot::Delayed {
                    kind, promotions, ..
                } => Some((None, kind, promotions)),
                Slot::DepartedSpy(promotions) => Some((None, spy?, promotions)),
                _ => None,
            })
    }

    // UnitCommands::Delete calls Kill with delayed death disabled.
    pub(in crate::state) fn release_spy_unit(&mut self, index: u16) {
        let member = Slot::Live(UnitInstance::Spy(index));
        if let Some(slot) = self.instances.slots.iter().position(|&s| s == member) {
            self.instances.release(slot);
        }
    }

    /// Travel and capture remove the unit. Return creates a fresh instance
    /// in departure order while keeping the player's stable roster index.
    pub fn off_map_spies(&self) -> &[u16] {
        &self.instances.away
    }

    pub(in crate::state) fn place_spy_instance(&mut self, index: usize, prior_promotions: u32) {
        let i = u16::try_from(index).expect("spy roster index");
        let slots = &mut self.instances;
        let agent = self.espionage.spies[index];
        let member = UnitInstance::Spy(i);
        if agent.is_some_and(|a| a.on_map()) {
            slots.away.retain(|&away| away != i);
            if !slots.slots.contains(&Slot::Live(member)) {
                slots.add(member);
            }
        } else {
            if let Some(slot) = slots.slots.iter_mut().find(|s| **s == Slot::Live(member)) {
                *slot = Slot::DepartedSpy(prior_promotions);
            }
            if agent.is_none() {
                slots.away.retain(|&away| away != i);
            } else if !slots.away.contains(&i) {
                slots.away.push(i);
            }
        }
    }
}
