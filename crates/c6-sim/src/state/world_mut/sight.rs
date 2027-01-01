use super::*;
use c6_core::BitSet;
use visibility::PlotKnowledge;

impl WorldMut<'_> {
    pub(crate) fn observe_plot(&mut self, player: PlayerId, plot: PlotId, reveal_resources: bool) {
        let p = self.players().get(player).unwrap();
        let i = plot.index();
        // A return to surveyed land usually changes only visibility.
        // Resource reporting can depend on the transition itself.
        if let Some(report) = self.runtime.plot_reports.get(i)
            && report.resource.is_none()
            && p.discovered.contains(i)
            && !p.surveyed_without_resources.contains(i)
            && p.remembered[i] == *report
        {
            self.set_plot_visible(player, plot, true);
            return;
        }
        let old = p.plot_knowledge(plot);
        let mut known = old;
        known.surveyed_without_resources &= !reveal_resources;
        // City-state reports depend on visibility before this sight gain.
        known.refresh(self, p, plot);
        known.visible = true;
        known.discovered = true;
        self.set_plot_knowledge(player, plot, old, known);
    }

    pub(crate) fn set_plot_knowledge(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        old: PlotKnowledge,
        new: PlotKnowledge,
    ) {
        let i = plot.index();
        let p = self.state.players.get_mut(player).unwrap();
        if old.memory.district_city != new.memory.district_city
            || old.memory.owner() != new.memory.owner()
        {
            p.trading_post_reports.retain(|&(_, site)| site != plot);
        }
        if new.memory != old.memory {
            p.remembered[i] = new.memory;
        }
        for (mask, before, after) in [
            (&mut p.visible, old.visible, new.visible),
            (&mut p.discovered, old.discovered, new.discovered),
            (
                &mut p.surveyed_without_resources,
                old.surveyed_without_resources,
                new.surveyed_without_resources,
            ),
        ] {
            if before != after {
                if after {
                    mask.insert(i);
                } else {
                    mask.remove(i);
                }
            }
        }
        if old.visible != new.visible {
            self.runtime.contacts.visible(player, plot, new.visible);
        }
        if old.discovered != new.discovered {
            self.state.update_map_tile(plot);
            self.state.discovery_changed(plot, player, new.discovered);
        } else if old.visible != new.visible {
            self.state.touch_plot(plot);
        }
        if self.board().resource(plot).is_some()
            || old.memory.resource.is_some()
            || new.memory.resource.is_some()
        {
            self.state
                .resource_knowledge_changed(player, plot, old, new);
        }
    }

    pub fn remember_plot(&mut self, player: PlayerId, plot: PlotId, memory: RememberedPlot) {
        if let Some(p) = self.players().get(player) {
            let old = p.plot_knowledge(plot);
            let mut known = old;
            known.discovered = true;
            known.surveyed_without_resources = false;
            known.memory = memory;
            self.set_plot_knowledge(player, plot, old, known);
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

    pub fn set_plot_visible(&mut self, player: PlayerId, plot: PlotId, visible: bool) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let i = plot.index();
        let changed = if visible {
            p.visible.insert(i)
        } else {
            p.visible.remove(i)
        };
        if !changed {
            return;
        }
        self.runtime.contacts.visible(player, plot, visible);
        let knowledge = (p.remembered[i].resource.is_some()
            || self.state.board.resource(plot).is_some())
        .then(|| p.plot_knowledge(plot));
        self.state.touch_plot(plot);
        if let Some(new) = knowledge {
            let old = PlotKnowledge {
                visible: !visible,
                ..new
            };
            self.state
                .resource_knowledge_changed(player, plot, old, new);
        }
    }

    pub fn set_plot_discovered(&mut self, player: PlayerId, plot: PlotId, discovered: bool) {
        if let Some(p) = self.players().get(player) {
            let old = p.plot_knowledge(plot);
            if old.discovered != discovered {
                self.set_plot_knowledge(player, plot, old, PlotKnowledge { discovered, ..old });
            }
        }
    }

    pub fn set_resource_survey(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        surveyed_without_resources: bool,
    ) {
        if let Some(p) = self.players().get(player) {
            let old = p.plot_knowledge(plot);
            if old.surveyed_without_resources != surveyed_without_resources {
                self.set_plot_knowledge(
                    player,
                    plot,
                    old,
                    PlotKnowledge {
                        surveyed_without_resources,
                        ..old
                    },
                );
            }
        }
    }

    pub fn set_remembered_plot(&mut self, player: PlayerId, plot: PlotId, memory: RememberedPlot) {
        if let Some(p) = self.players().get(player) {
            let old = p.plot_knowledge(plot);
            if old.memory != memory {
                self.set_plot_knowledge(player, plot, old, PlotKnowledge { memory, ..old });
            }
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

    pub(crate) fn offset_direct_detection(&mut self, owner: PlayerId, plot: PlotId, delta: i32) {
        offset(
            &mut self
                .state
                .players
                .get_mut(owner)
                .unwrap()
                .direct_detection_offsets,
            plot,
            delta,
        );
    }

    pub(crate) fn offset_combined_detection(&mut self, viewer: PlayerId, plot: PlotId, delta: i32) {
        offset(
            &mut self
                .state
                .players
                .get_mut(viewer)
                .unwrap()
                .detection_offsets,
            plot,
            delta,
        );
    }

    pub(crate) fn adjust_detection(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        amount: u32,
        added: bool,
        blocked: bool,
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        if blocked {
            let correction = if added {
                -(amount as i32)
            } else {
                amount as i32
            };
            offset(&mut p.detection_offsets, plot, correction);
            return;
        }
        let count = &mut self.runtime.sight_paths[player.index()][plot.index()].detected;
        let changed = if added {
            *count += amount;
            p.detection.insert(plot.index())
        } else {
            if amount > *count {
                offset(&mut p.detection_offsets, plot, (amount - *count) as i32);
            }
            *count = count.saturating_sub(amount);
            *count == 0 && p.detection.remove(plot.index())
        };
        if changed {
            self.state.touch_plot(plot);
        }
    }
}

impl WorldMut<'_> {
    pub fn fill_remembered(&mut self, player: PlayerId, snapshot: RememberedPlot) {
        for i in 0..self.board().plot_count() {
            self.set_remembered_plot(player, PlotId::from_index(i), snapshot);
        }
    }

    pub fn set_remembered_terrain(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        terrain: c6_rules::Terrain,
    ) {
        if let Some(p) = self.players().get(player) {
            let mut memory = p.remembered[plot.index()];
            memory.terrain = terrain;
            self.set_remembered_plot(player, plot, memory);
        }
    }
}

fn offset(counts: &mut Vec<(PlotId, i32)>, plot: PlotId, delta: i32) {
    if delta == 0 {
        return;
    }
    match counts.binary_search_by_key(&plot, |e| e.0) {
        Ok(i) => {
            counts[i].1 += delta;
            if counts[i].1 == 0 {
                counts.remove(i);
            }
        }
        Err(i) => counts.insert(i, (plot, delta)),
    }
}
