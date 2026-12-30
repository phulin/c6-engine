use super::{PlotId, WorldMut};
use crate::climate::Lowland;
use c6_core::RouteTier;

impl<S: crate::WorldSystems> WorldMut<'_, S> {
    pub fn clear_cliff(&mut self, a: PlotId, dir: c6_core::Direction) {
        if self.state.board.has_cliff_edge(a, dir)
            && let Some(b) = self.state.board.geometry.neighbor(a, dir)
        {
            self.state.board.cliff_mask[a.index()] &= !dir.bit();
            self.state.board.cliff_mask[b.index()] &= !dir.opposite().bit();
            self.plot_changed(a, true);
            self.plot_changed(b, true);
        }
    }

    pub fn set_lowland(&mut self, plot: PlotId, lowland: Lowland) {
        if self.state.board.lowland(plot).is_none() {
            self.state.board.lowland_order.push(plot);
        }
        self.state.board.lowlands[plot.index()] = Some(lowland);
        self.plot_changed(plot, true);
    }

    pub fn set_flooded(&mut self, plot: PlotId, value: bool) {
        let board = &mut self.state.board;
        if board.lowland(plot).is_none() || board.is_submerged(plot) {
            return;
        }
        if value {
            board.flooded.insert(plot.index());
        } else {
            board.flooded.remove(plot.index());
        }
        self.plot_changed(plot, true);
    }

    pub fn submerge_lowland(&mut self, plot: PlotId) {
        let b = &mut self.state.board;
        if b.lowland(plot).is_none() {
            return;
        }
        b.flooded.remove(plot.index());
        b.submerged.insert(plot.index());
        self.plot_changed(plot, true);
    }

    /// Land converted to water loses every incident river and cliff.
    pub fn remove_coastal_edges(&mut self, plot: PlotId) {
        for dir in c6_core::Direction::ALL {
            let b = &mut self.state.board;
            if let Some(n) = b.geometry.neighbor(plot, dir) {
                let bit = dir.opposite().bit();
                if (b.river_mask[n.index()] | b.cliff_mask[n.index()]) & bit != 0 {
                    b.river_mask[n.index()] &= !bit;
                    b.cliff_mask[n.index()] &= !bit;
                    self.plot_changed(n, true);
                }
            }
        }
        let b = &mut self.state.board;
        b.river_mask[plot.index()] = 0;
        b.cliff_mask[plot.index()] = 0;
        // Terrain::Builder clears crossings, but the river manager retains
        // its generated edge pairs and floodplain indices. A neighboring
        // inland bank still floods and counts its original edges for Dams.
        self.plot_changed(plot, true);
    }

    pub fn set_route_pillaged(&mut self, plot: PlotId, value: bool) {
        let board = &mut self.state.board;
        if board.route_tier(plot) == RouteTier::None {
            return;
        }
        if value {
            board.route_pillaged.insert(plot.index());
        } else {
            board.route_pillaged.remove(plot.index());
        }
        self.plot_changed(plot, true);
    }
}
