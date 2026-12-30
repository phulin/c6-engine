use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct Itinerary {
    pub origin: CityId,
    pub destination: CityId,
    pub path: Vec<PlotId>,
    // Most edges come from idle searches and never carry a route.
    pub history: Option<Box<TradeHistory>>,
}

impl Itinerary {
    pub fn current(&self, origin: CityId, destination: CityId) -> bool {
        self.origin == origin
            && self.destination == destination
            && !self.history.as_ref().is_some_and(|h| h.retired)
    }
}

/// Directed edge counters and the latest dispatch. Removals include
/// interrupted routes. Retired components cannot supply a live itinerary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeHistory {
    pub origin: CityId,
    pub destination: CityId,
    pub sender: PlayerId,
    pub recipient: PlayerId,
    pub starts: u32,
    pub removals: u32,
    pub last_route: c6_core::TradeRouteId,
    pub trader: UnitId,
    pub started_turn: u32,
    pub retired: bool,
    /// The last operation's index can exceed the refreshed path length.
    pub index: u32,
    pub outward: bool,
}

impl TradeRoute {
    /// The return countdown preserves the cursor through changes to the
    /// era minimum. Direction changes on departure from an endpoint.
    pub fn cursor(&self) -> (u32, bool) {
        let leg = self.path.len().saturating_sub(1) as u32;
        if leg == 0 {
            return (0, true);
        }
        let left = u32::from(self.turns_remaining) % (2 * leg);
        (leg - leg.abs_diff(left), left >= leg)
    }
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
