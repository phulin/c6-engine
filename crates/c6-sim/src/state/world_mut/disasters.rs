use super::{PlotId, WorldMut};
use crate::state::disasters::{HazardName, River, Volcano};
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
        let mut remaining = self.state.climate.disasters.volcanoes.clone();
        let mut ordered = Vec::with_capacity(remaining.len());
        for &(plot, named, turn) in rows {
            let index = remaining
                .iter()
                .position(|v| v.plot == plot)
                .ok_or("unknown or duplicate volcano")?;
            if self.state.board.natural_wonder(plot).is_some() || (!named && turn > 0) {
                return Err("invalid ordinary volcano");
            }
            let mut site = remaining.remove(index);
            site.name = HazardName::from_flag(named);
            site.active_since = (turn > 0).then_some(turn as u32);
            ordered.push(site);
        }
        if remaining
            .iter()
            .any(|v| self.state.board.natural_wonder(v.plot).is_none())
        {
            return Err("missing ordinary volcano");
        }
        ordered.extend(remaining);
        self.set_volcanoes(ordered);
        Ok(())
    }

    /// Finish importing an XP2 climate archive after installing the game
    /// turn, site registries, complete disaster history and player ledgers.
    /// Ordinary engine snapshots
    /// preserve both the live registry and usage statistics verbatim.
    pub fn resume_xp2_climate(&mut self) {
        let next = self.state.turn.saturating_add(1);
        self.update_disaster_indexes(next);
    }

    /// The game clock advances before random events. Hold radiation at its
    /// current strength until the fallout manager runs later in this round.
    pub fn begin_world_turn(&mut self) {
        for (_, until) in &mut self.state.fallout {
            *until += 1;
        }
        self.set_turn(self.state.turn + 1);
    }

    /// Decay all plots together, including fallout added by this turn's
    /// reactor accidents. Return each affected workforce only once.
    pub fn decay_fallout(&mut self) -> Vec<c6_core::CityId> {
        let mut reopened = Vec::new();
        let turn = self.state.turn;
        let mut expired = Vec::new();
        self.state.fallout.retain_mut(|(plot, until)| {
            *until -= 1;
            if *until > turn {
                return true;
            }
            expired.push(*plot);
            if let Some(city) = self.state.board.city_owner(*plot)
                && !reopened.contains(&city)
            {
                reopened.push(city);
            }
            false
        });
        for p in expired {
            self.map_changed(p, true);
        }
        reopened
    }

    /// Associate a floodplain with a named river. Unassigned floodplains
    /// cannot flood and are ineligible for Dams.
    pub fn set_floodplain(&mut self, plot: PlotId, river: u32, edges: u8) {
        self.add_river_bank(plot, river);
        let board = &mut self.state.board;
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
        self.state.weather_yields(&[plot]);
        self.map_changed(plot, true);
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
                .insert(end, crate::state::board::Floodplain { plot, river, edges });
        }
        self.state.weather_yields(&[plot]);
        self.map_changed(plot, true);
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
                        name: HazardName::Unnamed,
                        floods: [0; 3],
                    },
                );
                i
            });
        if !rivers[idx].banks.contains(&plot) {
            rivers[idx].banks.push(plot);
            let banks = &mut self.state.climate.disasters.banks;
            let end = banks.partition_point(|&(p, _)| p <= plot);
            banks.insert(end, (plot, river));
        }
    }

    pub(crate) fn discover_hazards(&mut self, actor: c6_core::PlayerId, plot: PlotId) {
        use crate::world::geography::choose_name;
        use c6_rules::NamePool;
        if self.board().feature(plot) == Feature::Volcano
            && self.board().natural_wonder(plot).is_none()
            && let Some(i) = self
                .state
                .climate
                .disasters
                .volcanoes
                .iter()
                .position(|v| v.plot == plot && !v.name.is_named())
            && let Some(name) = choose_name(self, actor, NamePool::Volcano)
        {
            self.state.climate.disasters.volcanoes[i].name = HazardName::Known(name, actor);
        }
        if !self.board().has_any_river(plot) {
            return;
        }
        let sites = &self.state.climate.disasters;
        let start = sites.banks.partition_point(|&(p, _)| p < plot);
        for row in start..sites.banks.len() {
            let sites = &self.state.climate.disasters;
            let (p, id) = sites.banks[row];
            if p != plot {
                break;
            }
            let i = sites.rivers.binary_search_by_key(&id, |r| r.id).unwrap();
            if !sites.rivers[i].name.is_named()
                && let Some(name) = choose_name(self, actor, NamePool::River)
            {
                self.state.climate.disasters.rivers[i].name = HazardName::Known(name, actor);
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
                name: HazardName::Unnamed,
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
        self.state.climate.disasters.add_fertility(plot, delta);
        self.state.weather_yields(&[plot]);
        self.map_changed(plot, true);
    }
}
