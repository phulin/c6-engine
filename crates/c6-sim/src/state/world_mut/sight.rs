use super::*;
use c6_core::BitSet;
impl WorldMut<'_> {
    pub fn set_plot_visible(&mut self, player: PlayerId, plot: PlotId, visible: bool) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let changed = if visible {
            p.visible.insert(plot.index())
        } else {
            p.visible.remove(plot.index())
        };
        if changed {
            self.state.touch_plot(plot);
        }
    }

    pub fn set_plot_discovered(&mut self, player: PlayerId, plot: PlotId, discovered: bool) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let changed = if discovered {
            p.discovered.insert(plot.index())
        } else {
            p.discovered.remove(plot.index())
        };
        if changed {
            self.state.chart_plot(plot);
        }
    }

    pub fn set_plot_detected(&mut self, player: PlayerId, plot: PlotId, detected: bool) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let changed = if detected {
            p.detection.insert(plot.index())
        } else {
            p.detection.remove(plot.index())
        };
        if changed {
            self.state.touch_plot(plot);
        }
    }

    pub fn set_resource_survey(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        surveyed_without_resources: bool,
    ) {
        if let Some(p) = self.state.players.get_mut(player) {
            if surveyed_without_resources {
                p.surveyed_without_resources.insert(plot.index());
            } else {
                p.surveyed_without_resources.remove(plot.index());
            }
        }
    }

    pub fn set_remembered_plot(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        snapshot: RememberedPlot,
    ) {
        if let Some(p) = self.state.players.get_mut(player) {
            if p.remembered[plot.index()].district_city != snapshot.district_city
                || p.remembered[plot.index()].owner() != snapshot.owner()
            {
                p.trading_post_reports.retain(|&(_, site)| site != plot);
            }
            p.remembered[plot.index()] = snapshot;
        }
    }

    pub fn clear_visible(&mut self, player: PlayerId) {
        let plots = self
            .state
            .players
            .get(player)
            .map(|p| {
                p.visible
                    .iter_ones()
                    .map(PlotId::from_index)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for plot in plots {
            self.set_plot_visible(player, plot, false);
        }
    }

    pub fn clear_discovered(&mut self, player: PlayerId) {
        let plots = self
            .state
            .players
            .get(player)
            .map(|p| {
                p.discovered
                    .iter_ones()
                    .map(PlotId::from_index)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for plot in plots {
            self.set_plot_discovered(player, plot, false);
        }
    }

    pub fn clear_detection(&mut self, player: PlayerId) {
        let plots = self
            .state
            .players
            .get(player)
            .map(|p| {
                p.detection
                    .iter_ones()
                    .map(PlotId::from_index)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for plot in plots {
            self.set_plot_detected(player, plot, false);
        }
    }

    pub(crate) fn replace_visible(&mut self, player: PlayerId, visible: BitSet) {
        let Some(mut old) = self.state.players.get(player).map(|p| p.visible.clone()) else {
            return;
        };
        let mut changed = Vec::new();
        old.replace_diff(&visible, |i| changed.push(c6_core::PlotId::new((i) as u32)));
        self.state.players.get_mut(player).unwrap().visible = visible;
        for plot in changed {
            self.state.touch_plot(plot);
        }
    }

    pub(crate) fn replace_detection(
        &mut self,
        player: PlayerId,
        detection: BitSet,
        offsets: Vec<(PlotId, i32)>,
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let mut changed = Vec::new();
        p.detection.replace_diff(&detection, |i| {
            changed.push(c6_core::PlotId::new((i) as u32))
        });
        p.detection = detection;
        p.detection_offsets = offsets;
        for plot in changed {
            self.state.touch_plot(plot);
        }
    }

    pub(crate) fn adjust_detection(
        &mut self,
        player: PlayerId,
        paths: &mut [crate::visibility::SightCount],
        plot: PlotId,
        amount: u32,
        added: bool,
        blocked: bool,
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let was_detected = p.detection.contains(plot.index());
        let count = &mut paths[plot.index()].detected;
        let correction = if blocked {
            if added {
                -(amount as i32)
            } else {
                amount as i32
            }
        } else if added {
            *count += amount;
            p.detection.insert(plot.index());
            if !was_detected {
                self.state.touch_plot(plot);
            }
            return;
        } else {
            let missing = amount.saturating_sub(*count);
            *count = count.saturating_sub(amount);
            if *count == 0 {
                p.detection.remove(plot.index());
            }
            missing as i32
        };
        if correction != 0 {
            match p.detection_offsets.binary_search_by_key(&plot, |e| e.0) {
                Ok(i) => {
                    p.detection_offsets[i].1 += correction;
                    if p.detection_offsets[i].1 == 0 {
                        p.detection_offsets.remove(i);
                    }
                }
                Err(i) => p.detection_offsets.insert(i, (plot, correction)),
            }
        }
        if was_detected != p.detection.contains(plot.index()) {
            self.state.touch_plot(plot);
        }
    }
}

impl WorldMut<'_> {
    pub fn fill_remembered(&mut self, player: PlayerId, snapshot: RememberedPlot) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.remembered.fill(snapshot);
        }
    }

    pub fn set_remembered_terrain(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        terrain: c6_rules::Terrain,
    ) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.remembered[plot.index()].terrain = terrain;
        }
    }
}
