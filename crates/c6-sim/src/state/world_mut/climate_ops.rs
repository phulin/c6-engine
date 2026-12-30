use super::*;
use crate::climate::Usage;
use crate::state::{
    climate::{Consumption, Fuel, MapSize},
    disasters::{Drought, Occurrence, Reactor, Storm},
};
use c6_core::{PlayerId, PlotId, ResourceKind};
use c6_rules::GameSpeed;
impl WorldMut<'_> {
    pub fn set_climate_map_size(&mut self, size: Option<MapSize>) {
        self.state.climate.map_size = size;
        self.state.refresh_climate();
    }

    pub fn set_climate_phase(&mut self, phase: u8) {
        self.state.climate.phase = phase;
        self.state.refresh_climate();
    }

    pub fn advance_climate_phase(&mut self, phase: u8, turn: u32) {
        self.state.climate.phase = phase;
        self.state.climate.disasters.history.push(Occurrence::new(
            turn,
            c6_rules::disasters::Source::SeaLevel,
            c6_rules::disasters::Severity::Phase(phase),
            PlotId::NONE,
        ));
        self.state.refresh_climate();
    }

    pub(crate) fn consume_fuel(
        &mut self,
        owner: PlayerId,
        resource: ResourceKind,
        usage: Usage,
        raw: i32,
        weighted: i32,
        emitted: i32,
    ) {
        let c = &mut self.state.climate;
        match usage {
            Usage::Power => c.power_emissions += emitted,
            Usage::Project => c.project_emissions += emitted,
            Usage::Unit => c.unit_emissions += emitted,
            Usage::Route => c.route_emissions += emitted,
        }
        let fuels = &mut c.account_mut(owner).fuels;
        let index = fuels
            .iter()
            .position(|fuel| fuel.resource == resource)
            .unwrap_or_else(|| {
                fuels.push(Fuel {
                    resource,
                    total: Consumption::default(),
                    turn: Consumption::default(),
                });
                fuels.len() - 1
            });
        fuels[index].total.weighted_q8 += weighted;
        fuels[index].total.raw_q8 += raw;
        fuels[index].turn.weighted_q8 += weighted;
        fuels[index].turn.raw_q8 += raw;
    }

    pub fn reset_fuel_turn(&mut self, owner: PlayerId) {
        for fuel in &mut self.state.climate.account_mut(owner).fuels {
            fuel.turn = Consumption::default();
        }
    }

    pub fn capture_carbon(&mut self, owner: PlayerId, amount: i32) {
        self.state.climate.account_mut(owner).captured += amount;
    }

    pub fn advance_climate(
        &mut self,
        speed: GameSpeed,
        turn: u32,
        majors: &[PlayerId],
        observed: bool,
    ) {
        crate::climate::advance_accounts(
            &mut self.state.climate,
            self.rules,
            speed,
            turn,
            majors,
            observed,
        );
    }

    pub fn set_initial_removable(&mut self, count: i32) {
        self.state.climate.initial_removable = Some(count);
    }

    pub fn set_removed_features(&mut self, count: i32) {
        self.state.climate.removed_features = count;
    }

    pub fn record_removed_features(&mut self, count: i32) {
        self.state.climate.removed_features += count;
    }

    pub fn set_melting_ice(&mut self, schedule: Vec<(PlotId, u8)>) {
        self.state.climate.melting_ice = schedule;
    }

    pub fn melt_ice(&mut self, phase: u8) -> Vec<PlotId> {
        let c = &mut self.state.climate;
        let mut melt = Vec::new();
        c.melting_ice.retain(|&(plot, loss)| {
            if phase == loss {
                melt.push(plot);
            }
            phase != loss
        });
        melt
    }

    pub fn age_reactors(&mut self) {
        for reactor in &mut self.state.climate.disasters.reactors {
            reactor.age += 1;
        }
    }

    pub fn register_reactor(&mut self, reactor: Reactor) {
        self.state.climate.disasters.reactors.push(reactor);
    }

    pub fn reset_reactor_age(&mut self, site: usize) {
        self.state.climate.disasters.reactors[site].age = 0;
    }

    pub fn record_reactor_accident(&mut self, site: usize, turn: u32) {
        self.state.climate.disasters.reactors[site].last_accident_turn = Some(turn);
    }

    pub fn set_hazard_chances(&mut self, chances: crate::state::climate::HazardChances) {
        self.state.climate.hazard_chances = chances;
        self.state.refresh_climate();
    }

    pub fn activate_volcano(&mut self, site: usize, turn: u32, activate: bool) {
        self.state.climate.disasters.volcanoes[site].active_since = activate.then_some(turn);
        self.state.refresh_climate();
    }

    pub fn add_disaster_history(&mut self, record: Occurrence) -> usize {
        let index = self.state.climate.disasters.history.len();
        self.state.climate.disasters.history.push(record);
        self.state.refresh_climate();
        index
    }

    pub fn record_disaster(
        &mut self,
        record: Occurrence,
        location: Option<crate::state::disasters::EventLocation>,
        fire: bool,
    ) {
        let d = &mut self.state.climate.disasters;
        if let Some(location) = location {
            d.locations.push((d.history.len(), location));
        }
        if fire {
            d.active_fires.push(d.history.len());
        }
        d.history.push(record);
        self.state.refresh_climate();
    }

    pub fn update_disaster_indexes(&mut self, next: u32) {
        use c6_rules::disasters::Source::*;
        let d = &mut self.state.climate.disasters;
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
                        && let Ok(j) = d.rivers.binary_search_by_key(&id, |r| r.id)
                    {
                        d.rivers[j].floods[event.severity.index()] += 1;
                    }
                }
                Volcano | Eyjafjallajokull | Kilimanjaro | Vesuvius => {
                    if let Some(v) = d.volcanoes.iter_mut().find(|v| v.plot == event.plot) {
                        v.eruptions[event.severity.index()] += 1;
                    }
                }
                ForestFire | RainforestFire if event.plot.is_some() && event.end_turn > next => {
                    d.active_fires.push(i)
                }
                _ => {}
            }
        }
        let c = &mut self.state.climate;
        c.power_emissions = 0;
        c.project_emissions = 0;
        c.route_emissions = 0;
        c.unit_emissions = 0;
        self.state.refresh_climate();
    }

    pub fn set_deforestation_counters(&mut self, removed: i32, planted: i32) {
        self.state.climate.removed_features = removed;
        self.state.climate.planted_woods = planted;
        self.state.refresh_climate();
    }
    pub fn set_climate_modifier_percent(&mut self, percent: i32) {
        self.state.climate.modifier_percent = percent;
        self.state.refresh_climate();
    }
    pub fn add_drought_record(&mut self, drought: Drought) {
        self.state.climate.disasters.droughts.push(drought);
        self.state.refresh_climate();
    }
    pub fn add_storm_record(&mut self, storm: Storm) {
        self.state.climate.disasters.storms.push(storm);
        self.state.refresh_climate();
    }
    pub fn set_active_fires(&mut self, indices: Vec<usize>) {
        self.state.climate.disasters.active_fires = indices;
        self.state.refresh_climate();
    }
    pub fn set_rivers(&mut self, rivers: Vec<crate::state::disasters::River>) {
        self.state.climate.disasters.rivers = rivers;
        self.state.refresh_climate();
    }

    pub fn set_climate_fixture(
        &mut self,
        phase: u8,
        map_size: Option<MapSize>,
        deforestation_points: i32,
    ) {
        let c = &mut self.state.climate;
        c.phase = phase;
        c.map_size = map_size;
        c.deforestation_points = deforestation_points;
        self.state.refresh_climate();
    }
    pub fn set_climate_account_totals(
        &mut self,
        owner: PlayerId,
        current: i32,
        previous: i32,
        captured: i32,
    ) {
        let a = self.state.climate.account_mut(owner);
        a.current = current;
        a.previous = previous;
        a.captured = captured;
        self.state.refresh_climate();
    }
    pub fn set_climate_totals(
        &mut self,
        first: Option<u32>,
        power: i32,
        project: i32,
        route: i32,
        unit: i32,
    ) {
        let c = &mut self.state.climate;
        c.first_consumption = first;
        c.power_emissions = power;
        c.project_emissions = project;
        c.route_emissions = route;
        c.unit_emissions = unit;
        self.state.refresh_climate();
    }

    pub fn start_drought(
        &mut self,
        history: usize,
        location: crate::state::disasters::EventLocation,
        plots: [PlotId; 7],
    ) {
        let d = &mut self.state.climate.disasters;
        d.locations.push((history, location));
        d.droughts.push(Drought {
            history,
            active: true,
            plots,
        });
        self.state.refresh_climate();
    }

    pub fn start_storm(&mut self, history: usize, center: PlotId, name: Option<(PlayerId, u8)>) {
        self.state.climate.disasters.storms.push(Storm {
            history,
            active: true,
            turn_end_plots: vec![center],
            affected: vec![],
            name,
        });
        self.state.refresh_climate();
    }

    pub fn end_drought(&mut self, index: usize) {
        self.state.climate.disasters.droughts[index].active = false;
        self.state.refresh_climate();
    }

    pub fn take_storm_affected(&mut self, index: usize) -> Vec<PlotId> {
        let plots = std::mem::take(&mut self.state.climate.disasters.storms[index].affected);
        self.state.refresh_climate();
        plots
    }

    pub fn advance_storm(
        &mut self,
        index: usize,
        history: usize,
        record: Occurrence,
        affected: Vec<PlotId>,
        last: bool,
    ) {
        let c = &mut self.state.climate;
        c.disasters.history[history] = record;
        let storm = &mut c.disasters.storms[index];
        storm.turn_end_plots.push(record.current);
        storm.active = !last;
        storm.affected = affected;
        self.state.refresh_climate();
    }

    pub fn record_event_count(
        &mut self,
        river: Option<u32>,
        site: usize,
        severity: c6_rules::disasters::Severity,
    ) {
        let d = &mut self.state.climate.disasters;
        let counts = if river.is_some() {
            &mut d.rivers[site].floods
        } else {
            &mut d.volcanoes[site].eruptions
        };
        counts[severity.index()] += 1;
        self.state.refresh_climate();
    }

    pub fn expire_fires(&mut self, turn: u32) {
        let d = &mut self.state.climate.disasters;
        d.active_fires.retain(|&idx| d.history[idx].end_turn > turn);
        self.state.refresh_climate();
    }

    pub fn set_carbon_account_current(&mut self, owner: PlayerId, current: i32) {
        self.state.climate.account_mut(owner).current = current;
        self.state.refresh_climate();
    }
    pub fn set_carbon_account_previous(&mut self, owner: PlayerId, previous: i32) {
        self.state.climate.account_mut(owner).previous = previous;
        self.state.refresh_climate();
    }
    pub fn set_carbon_account_captured(&mut self, owner: PlayerId, captured: i32) {
        self.state.climate.account_mut(owner).captured = captured;
        self.state.refresh_climate();
    }
    pub fn add_carbon_fuel(&mut self, owner: PlayerId, fuel: Fuel) {
        self.state.climate.account_mut(owner).fuels.push(fuel);
        self.state.refresh_climate();
    }
    pub fn add_melting_ice(&mut self, plot: PlotId, phase: u8) {
        self.state.climate.melting_ice.push((plot, phase));
        self.state.refresh_climate();
    }
    pub fn set_reactor_ages(&mut self, age: u32) {
        for reactor in &mut self.state.climate.disasters.reactors {
            reactor.age = age;
        }
        self.state.refresh_climate();
    }
    pub fn set_reactor_accident_turn(&mut self, site: usize, turn: Option<u32>) {
        self.state.climate.disasters.reactors[site].last_accident_turn = turn;
        self.state.refresh_climate();
    }
    pub fn set_river_named(&mut self, id: u32, named: bool) {
        if let Some(river) = self
            .state
            .climate
            .disasters
            .rivers
            .iter_mut()
            .find(|river| river.id == id)
        {
            river.named = named;
        }
        self.state.refresh_climate();
    }
    pub fn set_all_volcanoes_named(&mut self, named: bool) {
        for volcano in &mut self.state.climate.disasters.volcanoes {
            volcano.named = named;
        }
        self.state.refresh_climate();
    }
    pub fn set_volcanoes(&mut self, volcanoes: Vec<crate::state::disasters::Volcano>) {
        self.state.climate.disasters.volcanoes = volcanoes;
        self.state.refresh_climate();
    }
    pub fn clear_active_fires(&mut self) {
        self.state.climate.disasters.active_fires.clear();
        self.state.refresh_climate();
    }
    pub fn set_climate_emissions(&mut self, power: i32, project: i32, route: i32, unit: i32) {
        let c = &mut self.state.climate;
        c.power_emissions = power;
        c.project_emissions = project;
        c.route_emissions = route;
        c.unit_emissions = unit;
        self.state.refresh_climate();
    }
    pub fn set_climate_statistics(
        &mut self,
        worst: i32,
        average: i32,
        first: Option<u32>,
        deforestation_points: i32,
    ) {
        let c = &mut self.state.climate;
        c.worst_change = worst;
        c.average_change = average;
        c.first_consumption = first;
        c.deforestation_points = deforestation_points;
        self.state.refresh_climate();
    }
    pub fn set_deforestation_points(&mut self, points: i32) {
        self.state.climate.deforestation_points = points;
        self.state.refresh_climate();
    }
}
