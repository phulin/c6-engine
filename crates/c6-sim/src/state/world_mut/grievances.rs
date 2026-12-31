use super::{PlayerId, WorldMut};
use crate::state::{
    congress::Target,
    diplomacy::{GrievanceEntry, GrievanceReason},
};

impl WorldMut<'_> {
    pub(in crate::state) fn adjusted_grievances(
        &self,
        a: PlayerId,
        b: PlayerId,
        amount: i32,
    ) -> i32 {
        let c = self.state().congress();
        match c
            .outcome(Target::Grievances(a))
            .or_else(|| c.outcome(Target::Grievances(b)))
        {
            Some(true) => amount.wrapping_mul(200) / 100,
            Some(false) => amount.wrapping_mul(50) / 100,
            None => amount,
        }
    }

    /// Decay uses the balance directly. Incidents are logged individually,
    /// even if the generation modifier rounds a positive penalty to zero.
    pub fn record_grievances(
        &mut self,
        initiator: PlayerId,
        target: PlayerId,
        base: i32,
        reason: GrievanceReason,
    ) {
        if base <= 0 {
            return;
        }
        let mut amount = self.adjusted_grievances(initiator, target, base);
        if matches!(
            reason,
            GrievanceReason::CityReturned(_) | GrievanceReason::CityLiberated(_)
        ) {
            let d = self.state().diplomacy();
            let held = d.get(initiator, target).grievances - d.get(target, initiator).grievances;
            amount = amount.min(held);
            if amount <= 0 {
                return;
            }
            amount = -amount;
        }
        let turn = self.state().turn();
        self.change_grievance_balance(initiator, target, amount);
        self.state.diplomacy.grievance_log.push(GrievanceEntry {
            turn,
            initiator,
            target,
            amount,
            reason,
        });
    }
}
