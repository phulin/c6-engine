use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Itinerary {
    pub origin: CityId,
    pub destination: CityId,
    pub path: Vec<PlotId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeRoute {
    /// Outbound itinerary including both cities. The return leg walks it backwards.
    #[serde(default)]
    pub path: Vec<PlotId>,
    #[serde(default)]
    pub started_turn: u32,
    pub owner: PlayerId,
    pub origin: CityId,
    pub destination: CityId,
    /// Steps through the first eligible return, including the immediate
    /// first step until dispatch. World era changes can extend this.
    pub turns_remaining: u16,
    pub trader_unit: UnitId,
}
