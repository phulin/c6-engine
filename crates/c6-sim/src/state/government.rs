use c6_core::PolicyKind;
use c6_rules::{Dedication, PolicySlotKind};
use serde::{Deserialize, Serialize};

/// A zero-based position within a particular slot class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPosition {
    pub slot: PolicySlotKind,
    pub index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPlacement {
    pub position: PolicyPosition,
    pub policy: PolicyKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernmentReview {
    None,
    CivicUnlock,
    Considered,
}

/// XP2 expires active choices in the order selected. Heroic allows three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dedications([Option<Dedication>; 3]);

impl Dedications {
    pub fn iter(&self) -> impl Iterator<Item = Dedication> + '_ {
        self.0.iter().flatten().copied()
    }

    pub fn contains(&self, index: usize) -> bool {
        self.iter().any(|d| d as usize == index)
    }

    pub fn insert(&mut self, index: usize) -> bool {
        if self.contains(index) {
            return false;
        }
        let slot = self
            .0
            .iter_mut()
            .find(|d| d.is_none())
            .expect("too many dedications");
        *slot = Some(Dedication::ALL[index]);
        true
    }
}

// Transfer can leave an attached requirement met after the last district
// has silently recovered its old pillage state. Only those attachments
// need storage. Ordinary district counts always come from the board.
impl crate::state::Player {
    pub fn retained_specialty_requirement(
        &self,
        city: c6_core::CityId,
        source: c6_rules::ModifierSource,
        threshold: u8,
    ) -> bool {
        self.transferred_specialties
            .contains(&(city, source, threshold))
    }

    pub fn retained_district_bonuses(&self) -> &[(c6_core::CityId, c6_rules::CityState)] {
        &self.transferred_bonuses
    }

    pub(in crate::state) fn refresh_specialties(&mut self, city: c6_core::CityId) {
        self.transferred_bonuses.retain(|&(id, _)| id != city);
        self.transferred_specialties
            .retain(|&(id, _, _)| id != city);
    }
}
