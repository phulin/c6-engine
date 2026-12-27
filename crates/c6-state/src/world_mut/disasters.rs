use super::{Delta, PlotId, WorldMut};
use crate::disasters::{River, Volcano};
use c6_rules::Feature;

impl WorldMut<'_> {
    /// Associate a floodplain with a named river. Unassigned floodplains
    /// cannot flood and are ineligible for Dams.
    pub fn set_floodplain(&mut self, plot: PlotId, river: u32, edges: u8) {
        self.add_river_bank(plot, river);
        let board = &mut self.state.board;
        let record = crate::board::Floodplain {
            plot,
            river,
            edges: edges & board.river_mask[plot.index()],
        };
        let start = board
            .floodplains
            .partition_point(|f| f.plot.index() < plot.index());
        let end = start + board.floodplain_rivers(plot).len();
        board.floodplains.splice(start..end, [record]);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    /// Record one river segment without changing the primary assignment at a confluence.
    pub fn add_floodplain_edge(&mut self, plot: PlotId, river: u32, edge: u8) {
        self.add_river_bank(plot, river);
        let board = &mut self.state.board;
        let edges = edge & board.river_mask[plot.index()];
        if edges == 0 {
            return;
        }
        let end = board
            .floodplains
            .partition_point(|f| f.plot.index() <= plot.index());
        if let Some(record) = board.floodplains[..end]
            .iter_mut()
            .rev()
            .take_while(|f| f.plot == plot)
            .find(|f| f.river == river)
        {
            record.edges |= edges;
        } else {
            board
                .floodplains
                .insert(end, crate::board::Floodplain { plot, river, edges });
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn add_river_bank(&mut self, plot: PlotId, river: u32) {
        let rivers = &mut self.state.climate.disasters.rivers;
        let idx = rivers
            .binary_search_by_key(&river, |r| r.id)
            .unwrap_or_else(|i| {
                rivers.insert(
                    i,
                    River {
                        id: river,
                        banks: Vec::new(),
                        named: false,
                        floods: [0; 3],
                    },
                );
                i
            });
        if !rivers[idx].banks.contains(&plot) {
            rivers[idx].banks.push(plot);
            self.deltas.push(Delta::ClimateChanged);
        }
    }

    /// An ordinary volcano and each distinct river acquire a name the
    /// first time a major unit brings the plot into sight. Stock names
    /// affect eligibility, but their localized text is not simulated.
    pub fn discover_hazards(&mut self, plot: PlotId) {
        let sites = &mut self.state.climate.disasters;
        let mut draws = 0;
        if self.state.board.natural_wonder(plot).is_none()
            && let Some(v) = sites
                .volcanoes
                .iter_mut()
                .find(|v| v.plot == plot && !v.named)
        {
            v.named = true;
            draws += 1;
        }
        if self.state.board.has_any_river(plot) {
            for river in &mut sites.rivers {
                if !river.named && river.banks.contains(&plot) {
                    river.named = true;
                    draws += 1;
                }
            }
        }
        if draws > 0 {
            self.deltas.push(Delta::ClimateChanged);
            let stream = self.gameplay_rng();
            for _ in 0..draws {
                stream.advance();
            }
        }
    }

    pub(super) fn track_volcano(&mut self, plot: PlotId, new: Feature) {
        if new == self.state.board.feature(plot) {
            return;
        }
        let volcanoes = &mut self.state.climate.disasters.volcanoes;
        if new == Feature::Volcano {
            // Natural volcanoes register one event source for the whole footprint.
            let board = &self.state.board;
            if let Some(k) = board.natural_wonder(plot)
                && volcanoes
                    .iter()
                    .any(|v| board.natural_wonder(v.plot) == Some(k))
            {
                return;
            }
            volcanoes.push(Volcano {
                plot,
                named: false,
                active_since: self
                    .state
                    .board
                    .natural_wonder(plot)
                    .map(|_| self.state.turn),
                eruptions: [0; 3],
            });
        } else if self.state.board.feature(plot) == Feature::Volcano {
            volcanoes.retain(|v| v.plot != plot);
        } else {
            return;
        }
        self.deltas.push(Delta::ClimateChanged);
    }

    pub fn add_fertility(&mut self, plot: PlotId, delta: c6_core::Yields) {
        let f = &mut self.state.climate.disasters.fertility;
        match f.binary_search_by_key(&plot, |e| e.0) {
            Ok(i) => f[i].1 += delta,
            Err(i) => f.insert(i, (plot, delta)),
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }
}
