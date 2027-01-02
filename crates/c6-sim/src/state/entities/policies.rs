use super::{Player, PolicyKind};

impl Player {
    pub fn unit_production_rounding_q8(&self, kind: c6_core::UnitKind) -> i32 {
        self.unit_production_rounding
            .iter()
            .find(|row| row.0 == kind)
            .map_or(0, |row| row.1)
    }

    pub fn additional_policy_slots(&self) -> &[c6_rules::PolicySlotKind] {
        &self.additional_policy_slots
    }

    #[inline]
    pub fn policy_positions(&self) -> &[crate::state::PolicyPosition] {
        &self.policy_positions
    }

    pub fn policy_adjacency(&self, city: c6_core::CityId, card: PolicyKind) -> Option<i32> {
        self.policy_adjacencies
            .iter()
            .find_map(|&(c, k, n)| (c == city && k == card).then_some(n))
    }

    pub fn has_policy(&self, policy: PolicyKind) -> bool {
        self.active_policies.contains(&policy)
    }

    /// Slot presence and active GameEffects can differ after a rebuild.
    pub fn has_policy_effects(&self, policy: PolicyKind) -> bool {
        self.has_policy(policy) && !self.restored_policies.contains(&policy)
    }

    /// Includes retracted and obsolete policies, counting each only once.
    pub fn has_enacted_policy(&self, policy: PolicyKind) -> bool {
        self.enacted_policies.contains(policy.index())
    }

    pub fn policies_enacted(&self) -> u32 {
        self.enacted_policies.count()
    }
}

/// Each enterprise affects the same set of unit entries for its class.
/// Keep two signed Q8 corrections instead of a table for every unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IndustryRounding {
    pub military: i32,
    pub civilian: i32,
}

/// Residual Q8 ticks from retired production modifiers on this build queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectRounding {
    pub all: i32,
    pub space: i32,
    pub weapons: i32,
}

/// Signed BuildQueue remainders. Stock era bonuses cover all wonders
/// in a given era. District production and its buildings have separate rows.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConstructionRounding {
    /// AdjustCityAllMilitaryUnitsProduction includes support units.
    pub military: i32,
    /// Kilwa's production-kind adjustments belong to the city yield,
    /// separately from prices and individual order modifiers. Buildings
    /// and districts always gain and lose identical layers.
    pub kilwa_units: i32,
    pub kilwa_infrastructure: i32,
    pub all_districts: i32,
    pub all_wonders: i32,
    pub wonders: [i32; c6_rules::Era::Future as usize + 1],
    pub districts: Vec<(c6_core::DistrictKind, i32)>,
    pub buildings: Vec<(c6_core::DistrictKind, i32)>,
}

impl ConstructionRounding {
    pub fn for_district(rows: &[(c6_core::DistrictKind, i32)], kind: c6_core::DistrictKind) -> i32 {
        rows.iter().find(|row| row.0 == kind).map_or(0, |row| row.1)
    }
    pub fn record(
        rows: &mut Vec<(c6_core::DistrictKind, i32)>,
        kind: c6_core::DistrictKind,
        ticks: i32,
    ) {
        if let Some(row) = rows.iter_mut().find(|row| row.0 == kind) {
            row.1 += ticks;
        } else {
            rows.push((kind, ticks));
        }
    }
}
