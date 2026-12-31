//! Player-directed air transport and precision attacks. These are
//! explicit commands, independent of standard combat target selection.
use super::*;

impl PlayerView<'_> {
    pub fn can_paradrop(&self, unit: UnitId, to: PlotId) -> bool {
        movement::airlift::Flight::Paradrop.can_land(self.sim.state(), self.actor, unit, to)
    }

    pub fn iter_paradrop_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.own_unit(unit).into_iter().flat_map(move |u| {
            self.sim
                .state()
                .board()
                .geometry()
                .neighborhood(u.plot, movement::airlift::LONG_RANGE as u16)
                .filter(move |&p| self.can_paradrop(unit, p))
        })
    }
}
