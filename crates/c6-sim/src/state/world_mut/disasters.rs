use super::{PlotId, WorldMut};
use crate::state::disasters::{River, Volcano};
use c6_rules::Feature;

impl WorldMut<'_> {
    /// Restore the ordinary XP2 feature manager vector after loading plots.
    /// Both activity rolls and per-severity tickets use insertion order.
    /// Rows contain the plot, name presence and signed turn of activation.
    /// Reject incomplete or duplicate registries before changing state.
    pub fn restore_xp2_volcanoes(
        &mut self,
        rows: &[(PlotId, bool, i32)],
    ) -> Result<(), &'static str> {
        self.operation(|this| {
            let mut remaining = this.state.climate.disasters.volcanoes.clone();
            let mut ordered = Vec::with_capacity(remaining.len());
            for &(plot, named, turn) in rows {
                let index = remaining
                    .iter()
                    .position(|v| v.plot == plot)
                    .ok_or("unknown or duplicate volcano")?;
                if this.state.board.natural_wonder(plot).is_some() || (!named && turn > 0) {
                    return Err("invalid ordinary volcano");
                }
                let mut site = remaining.remove(index);
                site.named = named;
                site.active_since = (turn > 0).then_some(turn as u32);
                ordered.push(site);
            }
            if remaining
                .iter()
                .any(|v| this.state.board.natural_wonder(v.plot).is_none())
            {
                return Err("missing ordinary volcano");
            }
            ordered.extend(remaining);
            this.edit_climate(|climate| climate.disasters.volcanoes = ordered);
            Ok(())
        })
    }

    /// Finish importing an XP2 climate archive after installing the game
    /// turn, site registries, complete disaster history and player ledgers.
    /// Ordinary engine snapshots
    /// preserve both the live registry and usage statistics verbatim.
    pub fn resume_xp2_climate(&mut self) {
        self.operation(|this| {
            use c6_rules::disasters::Source::*;
            let next = this.state.turn.saturating_add(1);
            {
                this.edit_climate(|c| {
                    // ClimateData::InitializeLists uses the upcoming turn, not
                    // the saved turn. Failed location searches have no OneOff.
                    let d = &mut c.disasters;
                    // XP2 keeps separate per-site histories. Rebuild their severity
                    // counts from the global archive before the next weighted draw.
                    // A protected flood still consumes the first-occurrence bonus.
                    for river in &mut d.rivers {
                        river.floods = [0; 3];
                    }
                    for volcano in &mut d.volcanoes {
                        volcano.eruptions = [0; 3];
                    }
                    d.active_fires.clear();
                    for (i, event) in d.history.iter().enumerate() {
                        match event.source {
                            River => {
                                if let Some(id) = event.river
                                    && let Ok(i) = d.rivers.binary_search_by_key(&id, |r| r.id)
                                {
                                    d.rivers[i].floods[event.severity.index()] += 1;
                                }
                            }
                            Volcano | Eyjafjallajokull | Kilimanjaro | Vesuvius => {
                                if let Some(v) =
                                    d.volcanoes.iter_mut().find(|v| v.plot == event.plot)
                                {
                                    v.eruptions[event.severity.index()] += 1;
                                }
                            }
                            ForestFire | RainforestFire
                                if event.plot.is_some() && event.end_turn > next =>
                            {
                                d.active_fires.push(i)
                            }
                            _ => {}
                        }
                    }
                    c.power_emissions = 0;
                    c.project_emissions = 0;
                    c.route_emissions = 0;
                    c.unit_emissions = 0;
                });
            };
        })
    }

    /// The game clock advances before random events. Hold radiation at its
    /// current strength until the fallout manager runs later in this round.
    pub fn begin_world_turn(&mut self) {
        self.operation(|this| {
            for (_, until) in &mut this.state.fallout {
                *until += 1;
            }
            this.set_turn(this.state.turn + 1);
        })
    }

    /// Decay all plots together, including fallout added by this turn's
    /// reactor accidents. Return each affected workforce only once.
    pub fn decay_fallout(&mut self) -> Vec<c6_core::CityId> {
        self.operation(|this| {
            let mut reopened = Vec::new();
            let turn = this.state.turn;
            let mut expired = Vec::new();
            this.state.fallout.retain_mut(|(plot, until)| {
                *until -= 1;
                if *until > turn {
                    return true;
                }
                expired.push(*plot);
                if let Some(city) = this.state.board.city_owner(*plot)
                    && !reopened.contains(&city)
                {
                    reopened.push(city);
                }
                false
            });
            for p in expired {
                this.plot_changed(p, true);
            }
            reopened
        })
    }

    /// Associate a floodplain with a named river. Unassigned floodplains
    /// cannot flood and are ineligible for Dams.
    pub fn set_floodplain(&mut self, plot: PlotId, river: u32, edges: u8) {
        self.operation(|this| {
            this.add_river_bank(plot, river);
            let board = &mut this.state.board;
            let record = crate::state::board::Floodplain {
                plot,
                river,
                edges: edges & board.river_mask[plot.index()],
            };
            let start = board
                .floodplains
                .partition_point(|f| f.plot.index() < plot.index());
            let end = start + board.floodplain_rivers(plot).len();
            board.floodplains.splice(start..end, [record]);
            this.plot_changed(plot, true);
        })
    }

    /// Record one river segment without changing the primary assignment at a confluence.
    pub fn add_floodplain_edge(&mut self, plot: PlotId, river: u32, edge: u8) {
        self.operation(|this| {
            this.add_river_bank(plot, river);
            let board = &mut this.state.board;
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
                    .insert(end, crate::state::board::Floodplain { plot, river, edges });
            }
            this.plot_changed(plot, true);
        })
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
            let stream = &mut self.state.rng.gameplay;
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
    }

    pub fn add_fertility(&mut self, plot: PlotId, delta: c6_core::Yields) {
        self.operation(|this| {
            this.state.climate.disasters.add_fertility(plot, delta);
            this.plot_changed(plot, true);
        })
    }
}
