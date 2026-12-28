use super::{Player, PolicyKind};

impl Player {
    pub fn additional_policy_slots(&self) -> &[c6_rules::PolicySlotKind] {
        &self.additional_policy_slots
    }

    #[inline]
    pub fn policy_positions(&self) -> &[crate::PolicyPosition] {
        &self.policy_positions
    }

    pub fn has_policy(&self, policy: PolicyKind) -> bool {
        self.active_policies.contains(&policy)
    }

    /// Includes retracted and obsolete policies, counting each only once.
    pub fn has_enacted_policy(&self, policy: PolicyKind) -> bool {
        self.enacted_policies.contains(policy.index())
    }

    pub fn policies_enacted(&self) -> u32 {
        self.enacted_policies.count()
    }
}
