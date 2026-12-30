use super::{Player, ResourceKind};

/// XP2's per-turn counters, independent of stockpile transfers and reservations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceRate {
    /// Plot extraction only. Direct grants increase stock separately.
    pub extracted: i32,
    /// Requested upkeep, even when the stockpile ran out.
    pub units: i32,
    /// Resources converted, excluding unserved power demand.
    pub power: i32,
}

impl ResourceRate {
    /// A negative balance triggers AdvisorNegativeResourceRate.
    pub fn net(self) -> i32 {
        self.extracted - self.units - self.power
    }
}

impl Player {
    /// Last activation's counters. Production, losses and changes to
    /// improvements do not retroactively change the opening samples.
    pub fn resource_rate(&self, resource: ResourceKind) -> ResourceRate {
        let read = |rows: &[(ResourceKind, i32)]| {
            rows.iter()
                .find(|(k, _)| *k == resource)
                .map_or(0, |&(_, n)| n)
        };
        ResourceRate {
            extracted: read(&self.extracted_resources),
            units: read(&self.unit_demand),
            power: read(&self.power_fuel),
        }
    }
}
