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
