//! Aircraft stay linked to their physical base while deployed on patrol.
use c6_core::{CityId, DistrictId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Base {
    Center(CityId),
    Aerodrome(DistrictId),
    Carrier(UnitId),
    Airstrip(PlotId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flight {
    pub unit: UnitId,
    pub base: Base,
    pub patrol: Option<PlotId>,
    pub last_intercept: Option<u32>,
}

impl Base {
    /// A deployed fighter occupies its patrol plot. Its parent still owns
    /// the reserved slot and determines the deployment radius.
    pub fn plot(self, state: &crate::state::GameState) -> Option<PlotId> {
        match self {
            Self::Center(id) => Some(state.cities().get(id)?.plot),
            Self::Aerodrome(id) => Some(state.districts().get(id)?.plot),
            Self::Carrier(id) => Some(state.units().get(id)?.plot),
            Self::Airstrip(plot) => Some(plot),
        }
    }
}
