use super::{PlotId, WorldMut};
use crate::state::climate::Lowland;
use c6_core::RouteTier;

impl WorldMut<'_> {
    pub fn clear_cliff(&mut self, a: PlotId, dir: c6_core::Direction) {
        self.operation(|this| {
            if this.state.board.has_cliff_edge(a, dir)
                && let Some(b) = this.state.board.geometry.neighbor(a, dir)
            {
                this.state.board.cliff_mask[a.index()] &= !dir.bit();
                this.state.board.cliff_mask[b.index()] &= !dir.opposite().bit();
                this.plot_changed(a, true);
                this.plot_changed(b, true);
            }
        })
    }

    pub fn set_lowland(&mut self, plot: PlotId, lowland: Lowland) {
        self.operation(|this| {
            if this.state.board.lowland(plot).is_none() {
                this.state.board.lowland_order.push(plot);
            }
            this.state.board.lowlands[plot.index()] = Some(lowland);
            this.plot_changed(plot, true);
        })
    }

    pub fn set_flooded(&mut self, plot: PlotId, value: bool) {
        self.operation(|this| {
            let board = &mut this.state.board;
            if board.lowland(plot).is_none() || board.is_submerged(plot) {
                return;
            }
            if value {
                board.flooded.insert(plot.index());
            } else {
                board.flooded.remove(plot.index());
            }
            this.plot_changed(plot, true);
        })
    }

    pub fn submerge_lowland(&mut self, plot: PlotId) {
        self.operation(|this| {
            let b = &mut this.state.board;
            if b.lowland(plot).is_none() {
                return;
            }
            b.flooded.remove(plot.index());
            b.submerged.insert(plot.index());
            this.plot_changed(plot, true);
        })
    }

    /// Land converted to water loses every incident river and cliff.
    pub fn remove_coastal_edges(&mut self, plot: PlotId) {
        self.operation(|this| {
            for dir in c6_core::Direction::ALL {
                let b = &mut this.state.board;
                if let Some(n) = b.geometry.neighbor(plot, dir) {
                    let bit = dir.opposite().bit();
                    if (b.river_mask[n.index()] | b.cliff_mask[n.index()]) & bit != 0 {
                        b.river_mask[n.index()] &= !bit;
                        b.cliff_mask[n.index()] &= !bit;
                        this.plot_changed(n, true);
                    }
                }
            }
            let b = &mut this.state.board;
            b.river_mask[plot.index()] = 0;
            b.cliff_mask[plot.index()] = 0;
            // Terrain::Builder clears crossings, but the river manager retains
            // its generated edge pairs and floodplain indices. A neighboring
            // inland bank still floods and counts its original edges for Dams.
            this.plot_changed(plot, true);
        })
    }

    pub fn set_route_pillaged(&mut self, plot: PlotId, value: bool) {
        self.operation(|this| {
            let board = &mut this.state.board;
            if board.route_tier(plot) == RouteTier::None {
                return;
            }
            if value {
                board.route_pillaged.insert(plot.index());
            } else {
                board.route_pillaged.remove(plot.index());
            }
            this.plot_changed(plot, true);
        })
    }
}
