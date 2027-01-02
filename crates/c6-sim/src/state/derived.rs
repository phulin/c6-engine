//! Snapshot-local indexes. Clones share computed entries until the first edit.
mod supply;
use super::GameState;
use crate::diplomacy::loyalty::{LoyaltyPressure, Neighbor, PressureSource, Side};
use crate::economy::{self, envoys, regional};
use crate::movement::navigation::LiveMap;
use c6_core::{BitMask64, BitSet, CityId, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::Terrain;
use std::sync::Arc;

#[derive(Default, Clone)]
pub(super) struct Cache {
    values: Arc<Derived>,
}

// Both passes depend on the native clockwise order, including ties.
// The city center (slot zero) never consumes a worker.
#[derive(Debug, Default, Clone, PartialEq)]
struct WorkArea {
    plots: Arc<[PlotId]>,
    jobs: BitMask64,
    tourism: BitMask64,
    // Includes grants on plots outside the three working rings.
    housing: i32,
    land: economy::LandIncome,
}

// A district can be known under fog. Observers receive the latest value
// on their own activation, never in the middle of someone else's turn.
#[derive(Default, Clone)]
struct WarTarget {
    observers: BitMask64,
    pending: BitMask64,
    base: i32,
}

impl Cache {
    pub(super) fn pressure_titles(&mut self, player: &super::Player) {
        Arc::make_mut(&mut self.values)
            .effects
            .pressure_titles(player);
    }

    pub(super) fn war_survey(
        &mut self,
        actor: PlayerId,
    ) -> impl Iterator<Item = (CityId, i32)> + '_ {
        Arc::make_mut(&mut self.values)
            .war_targets
            .iter_mut()
            .enumerate()
            .filter_map(move |(i, t)| {
                t.pending
                    .remove(actor.index())
                    .then_some((CityId::from_index(i), t.base))
            })
    }

    pub(super) fn surveyed(&self) -> &[Vec<u32>] {
        &self.values.surveyed
    }
}

// Storage and initialization history are never part of simulation identity.
impl PartialEq for Cache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Cache {}
impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Derived")
    }
}
// A copy-on-write fork can advance through the same local tick values.
#[derive(Default)]
struct Branch(u64);
impl Branch {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}
impl Clone for Branch {
    fn clone(&self) -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct EnvoyLead {
    pub most: i32,
    pub patron: Option<PlayerId>,
}

#[derive(Clone, Default)]
pub(crate) struct Derived {
    pub(super) envoy_leads: Vec<EnvoyLead>,
    pub(super) named_minors: Vec<BitMask64>,
    branch: Branch,
    pub(crate) tick: u64,
    pub(crate) diplomacy: u64,
    economy: u64,
    blocks: Vec<u64>,
    pub(crate) tile_tick: Vec<u64>,
    surveyed: Vec<Vec<u32>>,
    pub(crate) player_tick: Vec<u64>,
    pub(crate) city_tick: Vec<u64>,
    units: Arc<UnitIndex>,
    pub(crate) map: Arc<LiveMap>,
    pub(crate) trade: crate::economy::trade::TradeIncome,
    pub(crate) hazards: Vec<(PlotId, u16)>,
    pub(crate) trade_tiles: Arc<Vec<Option<economy::trade::Tile>>>,
    pub(crate) floods: crate::economy::trade::Floods,
    pub(crate) frontiers: Vec<Vec<economy::borders::Candidate>>,
    work_areas: Vec<WorkArea>,
    pub(crate) renewable_sites: Vec<Vec<PlotId>>,
    war_targets: Vec<WarTarget>,
    pub(crate) loyalty: Vec<LoyaltyPressure>,
    pub(crate) neighbors: Vec<Vec<Neighbor>>,
    pub(crate) supply: Vec<Arc<supply::Inventory>>,
    deposits: Arc<std::collections::BTreeMap<PlotId, (PlayerId, c6_core::ResourceKind)>>,
    tiles: Arc<Vec<crate::economy::TileDerived>>,

    pub(crate) envoys: Vec<Arc<envoys::Schedule>>,
    pub(crate) providers: Vec<Vec<regional::Provider>>,
    recipients: Vec<Vec<CityId>>,
    structures: Vec<Arc<economy::Structures>>,
    pub(crate) parts: Vec<Option<Arc<crate::economy::CityParts>>>,
    pub(crate) assignments: Vec<Option<Arc<economy::citizens::Assignment>>>,
    pub(crate) effects: crate::modifiers::Effects,
    pub(crate) commanders: crate::progression::great_people::military::Commanders,
    pub(crate) guidance: Vec<usize>,
}
impl Derived {
    pub(crate) fn branch(&self) -> u64 {
        self.branch.0
    }
    pub(crate) fn changed_plots(&self, since: u64) -> impl Iterator<Item = PlotId> + '_ {
        self.blocks
            .iter()
            .enumerate()
            .filter(move |(_, t)| **t > since)
            .flat_map(move |(block, _)| {
                let first = block * 64;
                self.tile_tick[first..(first + 64).min(self.tile_tick.len())]
                    .iter()
                    .enumerate()
                    .filter(move |(_, t)| **t > since)
                    .map(move |(i, _)| PlotId::from_index(first + i))
            })
    }
}
impl GameState {
    pub(crate) fn derived(&self) -> &Derived {
        &self.derived.values
    }

    pub(crate) fn map_for_edit(&mut self) -> (&super::Board, &mut LiveMap) {
        let d = Arc::make_mut(&mut self.derived.values);
        (&self.board, Arc::make_mut(&mut d.map))
    }

    pub(super) fn build_indexes(&mut self) {
        for (_, city) in self.cities.iter_mut() {
            city.update_majority();
        }
        let count = self.board().plot_count();
        let mut tiles = vec![economy::TileDerived::default(); count];
        for (i, tile) in tiles.iter_mut().enumerate() {
            tile.adjacent_terrain = self.neighbor_terrain_mask(PlotId::from_index(i));
        }
        let mut indexes = Derived {
            branch: Branch::new(),
            named_minors: vec![BitMask64::EMPTY; c6_rules::CityState::ALL.len()],
            hazards: (0..count)
                .filter_map(|i| {
                    let p = PlotId::from_index(i);
                    let damage = self.board.feature_danger(p, self.board.feature(p));
                    (damage != 0).then_some((p, u16::from(damage)))
                })
                .collect(),
            blocks: vec![0; count.div_ceil(64)],
            tiles: Arc::new(tiles),
            trade_tiles: Arc::new(
                (0..count)
                    .map(|i| economy::trade::Tile::at(self, PlotId::from_index(i)))
                    .collect(),
            ),
            guidance: vec![0; self.players().slot_count()],
            tile_tick: vec![0; count],
            player_tick: vec![0; self.players().slot_count()],
            city_tick: vec![0; self.cities().slot_count()],
            units: Arc::new(UnitIndex::new(self)),
            supply: vec![Default::default(); self.players().slot_count()],
            ..Default::default()
        };
        for &record in &self.great_people().past {
            if let Some((owner, id)) = record.recipient
                && self.units().get(id).is_some_and(|u| u.owner == owner)
            {
                indexes.commanders.add(record);
            }
        }
        for (id, u) in self.units().iter() {
            if self
                .unit_grants(id)
                .training
                .has(c6_rules::training::Training::GuruGuidance)
            {
                indexes.guidance[u.owner.index()] += 1;
            }
        }
        for (id, route) in self.trade_routes().iter() {
            indexes.trade.register(id, route);
        }
        self.derived.values = Arc::new(indexes);
        self.index_surveys();
        for i in 0..self.players().slot_count() {
            self.index_minor(PlayerId::from_index(i), None);
        }
        if self.players().slot_count() != 0 {
            self.init_cities();
            self.init_supplies();
            for i in 0..self.diplomacy().deals().len() {
                let deal = &self.diplomacy().deals()[i];
                if deal.active {
                    self.deal_deliveries(&deal.clone(), 1);
                }
            }
        }
        self.derived_mut().map = Arc::new(LiveMap::build(self));
    }

    pub(super) fn active_commanders(
        &mut self,
    ) -> &mut crate::progression::great_people::military::Commanders {
        &mut self.derived_mut().commanders
    }

    pub(super) fn guidance_changed(&mut self, owner: PlayerId, granted: bool) {
        let guidance = &mut self.derived_mut().guidance;
        if guidance.len() <= owner.index() {
            guidance.resize(owner.index() + 1, 0);
        }
        if granted {
            guidance[owner.index()] += 1;
        } else {
            guidance[owner.index()] -= 1;
            if guidance[owner.index()] == 0
                && let Some(p) = self.players.get(owner)
            {
                for &unit in &p.units {
                    if let Some(g) = self.unit_grants.get_mut(unit.index()) {
                        g.retained_guidance = false;
                    }
                }
            }
        }
    }

    pub(super) fn derived_mut(&mut self) -> &mut Derived {
        Arc::make_mut(&mut self.derived.values)
    }

    // The bootstrap path and the operations below use the same calculators.
    fn refresh_all_effects(&mut self) {
        let mut effects = crate::modifiers::Effects::default();
        for (id, _) in self.players().iter() {
            effects.refresh_player(self, id);
            effects.refresh_units(self, id);
        }
        for (id, _) in self.cities().iter() {
            effects.refresh_city(self, id);
        }
        self.derived_mut().effects = effects;
    }
    pub(super) fn refresh_unit_tables(&mut self, id: PlayerId) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.refresh_units(self, id);
        self.derived_mut().effects = effects;
    }

    pub(super) fn unit_effects_changed(
        &mut self,
        id: PlayerId,
        edit: c6_rules::modifier::CityChange,
    ) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.change_units(self, id, edit);
        self.derived_mut().effects = effects;
    }

    pub(super) fn unit_tables(&mut self, id: UnitId) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.refresh_unit(self, id);
        self.derived_mut().effects = effects;
    }

    pub(super) fn unit_effects_mut(&mut self, id: UnitId) -> &mut crate::modifiers::UnitEffects {
        self.derived_mut().effects.unit_mut(id)
    }

    pub(super) fn formation_changed(&mut self, id: UnitId) {
        use c6_rules::Channel::{AntiAirStrength, BombardFormationStrength, FormationStrength};
        let u = self.units().get(id).unwrap();
        let ctx = crate::modifiers::Evaluation::for_unit(self, u.id);
        // Include any independent AA grants, such as the GDR upgrade.
        let strengths =
            [FormationStrength, BombardFormationStrength, AntiAirStrength].map(|channel| {
                (
                    channel,
                    ctx.scalar_contributions(c6_rules::TargetKind::Unit, channel, |_, _| {}),
                )
            });
        self.derived_mut().effects.set_formation(id, strengths);
    }

    pub(super) fn unit_promoted(&mut self, id: UnitId, index: usize) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.grant_promotion(self, id, index);
        self.derived_mut().effects = effects;
    }

    fn neighbor_terrain_mask(&self, plot: PlotId) -> u8 {
        let b = self.board();
        b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .fold(0, |bits, n| bits | (1 << b.terrain(n) as u8))
    }

    pub(super) fn terrain_changed(&mut self, plot: PlotId) {
        for p in self
            .board()
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let mask = self.neighbor_terrain_mask(p);
            Arc::make_mut(&mut self.derived_mut().tiles)[p.index()].adjacent_terrain = mask;
        }
    }

    pub(crate) fn adjacent_terrain(&self, p: PlotId, terrain: Terrain) -> bool {
        self.tile(p).adjacent_terrain & (1 << terrain as u8) != 0
    }

    pub(crate) fn adjacent_land(&self, p: PlotId) -> bool {
        const WATER: u8 = (1 << Terrain::Coast as u8) | (1 << Terrain::Ocean as u8);
        self.tile(p).adjacent_terrain & !WATER != 0
    }

    fn refresh_appeal(&mut self, plots: &[PlotId]) -> bool {
        let mut district_changed = false;
        // Every appeal value must be current before calculating yields.
        for &p in plots {
            let i = p.index();
            let appeal = self
                .board
                .recorded_appeal
                .iter()
                .find_map(|&(plot, value)| (plot == p).then_some(value))
                .unwrap_or_else(|| crate::progression::parks::calculate_appeal(self, p));
            if self.tile(p).appeal != appeal {
                district_changed |= self.board.district(p).is_some();
                Arc::make_mut(&mut self.derived_mut().tiles)[i].appeal = appeal;
            }
        }
        district_changed
    }

    // Machu Picchu changes district adjacency across the empire without
    // changing ordinary land yields or appeal.
    pub(super) fn district_adjacencies(&mut self, city: CityId) {
        let Some(c) = self.cities.get(city) else {
            return;
        };
        for i in 0..c.districts.len() {
            let id = self.cities.get(city).unwrap().districts[i];
            if let Some(d) = self.districts.get(id) {
                self.tile_output(&[d.plot]);
            }
        }
    }

    pub(super) fn tile_output(&mut self, plots: &[PlotId]) {
        for &p in plots {
            let tile = economy::TileDerived::build(self, p);
            self.install_tile(p, tile);
        }
    }

    fn update_work_area(&mut self, id: CityId, p: PlotId, job_change: Option<bool>, tourism: bool) {
        let Some(i) = self.derived().work_areas[id.index()]
            .plots
            .iter()
            .position(|&q| q == p)
        else {
            return;
        };
        let d = self.derived_mut();
        let area = &mut d.work_areas[id.index()];
        if tourism {
            area.tourism.insert(i);
        } else {
            area.tourism.remove(i);
        }
        if i != 0
            && let Some(open) = job_change
        {
            if open {
                area.jobs.insert(i);
            } else {
                area.jobs.remove(i);
            }
            d.assignments[id.index()] = None;
        }
    }

    fn install_tile(&mut self, p: PlotId, tile: economy::TileDerived) -> bool {
        let mut worked = false;
        if let Some(city) = self.board.city_owner(p) {
            let old = self.tile(p);
            let housing = tile.housing - old.housing;
            let old_site = old.site;
            let jobs = (old.jobs() != tile.jobs()).then_some(tile.jobs().is_some());
            let tourism_changed = old.tourism_site != tile.tourism_site;
            let delta = tile.worker_yields() - old.worker_yields();
            if delta != c6_core::Yields::ZERO
                && let Some(c) = self.cities().get(city)
                && p != c.plot
            {
                let workers = c.worked_plots.iter().filter(|&&q| p == q).count();
                if workers > 0
                    && let Some(parts) = &mut self.derived_mut().parts[city.index()]
                {
                    worked = true;
                    let parts = Arc::make_mut(parts);
                    for _ in 0..workers {
                        parts.worked += delta;
                    }
                }
            }
            if jobs.is_some() || tourism_changed {
                self.update_work_area(city, p, jobs, tile.tourism_site);
            }
            if housing != 0 {
                self.derived_mut().work_areas[city.index()].housing += housing;
            }
            if old_site != tile.site {
                let rules = self.rules();
                let land = &mut self.derived_mut().work_areas[city.index()].land;
                land.change(rules, old_site, -1);
                land.change(rules, tile.site, 1);
            }
            if self.tile(p).renewable != tile.renewable {
                self.renewable_site(city, p, tile.renewable);
            }
        }
        Arc::make_mut(&mut self.derived_mut().tiles)[p.index()] = tile;
        worked
    }

    // Building and district rows read the installed effects and plot yields.
    // Neither calculation reads the structure totals it updates.
    pub(super) fn building_income(&mut self, id: CityId, kind: c6_core::BuildingKind) {
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        if let Some(c) = self.cities().get(id) {
            Arc::make_mut(&mut sites[id.index()]).building_changed(self, c, kind);
        }
        self.derived_mut().structures = sites;
        self.local_income(id);
    }

    pub(super) fn policy_income(
        &mut self,
        id: CityId,
        mut buildings: c6_core::BitMask128,
        roles: c6_core::BitMask64,
    ) -> bool {
        let c = self.cities().get(id).unwrap();
        buildings.0 &= c.buildings.0 & !c.pillaged_buildings.0;
        if buildings.is_empty() && roles.is_empty() {
            return false;
        }
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        let city = self.cities().get(id).unwrap();
        let mut changed = false;
        for i in buildings.iter_ones() {
            Arc::make_mut(&mut sites[id.index()]).building_changed(
                self,
                city,
                self.rules().buildings[i].kind,
            );
            changed = true;
        }
        if !roles.is_empty() {
            for &district in &city.districts {
                if let Some(d) = self.districts().get(district)
                    && d.completed
                    && roles.contains(self.rules().district(d.kind).role as usize)
                {
                    Arc::make_mut(&mut sites[id.index()]).district(self, city, d);
                    changed = true;
                }
            }
        }
        self.derived_mut().structures = sites;
        if changed {
            self.local_income(id);
        }
        changed
    }

    pub(super) fn forget_district_income(&mut self, city: CityId, id: c6_core::DistrictId) {
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        Arc::make_mut(&mut sites[city.index()]).remove_district(self, id);
        self.derived_mut().structures = sites;
    }

    // The district's own entertainment already counts for the quest
    // reward, including if a new suzerain reprices the whole empire.
    pub(super) fn grant_district_entertainment(&mut self, district: &super::District) {
        let amount = self.rules().district(district.kind).entertainment;
        if amount == 0 || district.pillaged {
            return;
        }
        let city = district.city;
        let host = Arc::make_mut(&mut self.derived_mut().structures[city.index()]);
        if host.add_entertainment(district.kind, amount) {
            self.change_amenities(city, amount);
        }
    }

    pub(super) fn district_grant_changed(&mut self, id: c6_core::DistrictId) {
        let Some(&d) = self.districts().get(id) else {
            return;
        };
        let city = d.city;
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        if let Some(c) = self.cities().get(city) {
            Arc::make_mut(&mut sites[city.index()]).district(self, c, &d);
        }
        self.derived_mut().structures = sites;
        self.local_income(city);
    }

    pub(super) fn district_income(&mut self, id: CityId) {
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        if let Some(c) = self.cities().get(id) {
            Arc::make_mut(&mut sites[id.index()]).districts_changed(self, c);
        }
        self.derived_mut().structures = sites;
        self.local_income(id);
    }

    // Changes of ownership, religion or city-wide policy can affect every
    // building and district in the city, even without a tile edit.
    pub(super) fn reprice_structures(&mut self, id: CityId) {
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        if let Some(c) = self.cities().get(id) {
            Arc::make_mut(&mut sites[id.index()]).reprice(self, c);
        }
        self.derived_mut().structures = sites;
        self.refresh_city_totals(id, true);
    }

    fn refresh_city_totals(&mut self, id: CityId, include_works: bool) {
        let Some(city) = self.cities().get(id) else {
            return;
        };
        let prior = self.derived().parts[id.index()].as_deref();
        let works = if let Some(p) = prior
            && !include_works
        {
            p.works
        } else {
            crate::progression::works::owner_output(self, city).0
        };
        let worked = prior.map_or_else(
            || economy::worked(self, city, &city.worked_plots),
            |p| p.worked,
        );
        let mut local = economy::city_totals(
            self,
            city,
            &self.derived().structures[id.index()],
            worked,
            works,
        );
        let slot = &mut self.derived_mut().parts[id.index()];
        if let Some(parts) = slot {
            local.output = parts.output;
            *Arc::make_mut(parts) = local;
        } else {
            *slot = Some(Arc::new(local));
        }
        self.touch_city(id);
        // Happiness predicates read the installed amenity totals.
        self.refresh_output(id);
    }

    pub(super) fn refresh_output(&mut self, id: CityId) {
        let Some(city) = self.cities().get(id) else {
            return;
        };
        let Some(parts) = &self.derived().parts[id.index()] else {
            return;
        };
        let order = city.active_order().map(|o| o.item);
        let next = economy::calculate_output(self, city, parts, order);
        if next != parts.output {
            Arc::make_mut(self.derived_mut().parts[id.index()].as_mut().unwrap()).output = next;
            self.touch_city(id);
            self.war_value_changed(id);
        }
    }

    pub(super) fn war_value_changed(&mut self, id: CityId) {
        let Some(c) = self.cities.get(id) else { return };
        let base = crate::combat::history::city_base(self, c);
        let target = &mut self.derived_mut().war_targets[id.index()];
        if target.base != base {
            target.base = base;
            target.pending = target.observers;
        }
    }

    pub(super) fn war_sites_changed(&mut self, id: CityId) {
        let Some(c) = self.cities.get(id) else { return };
        let mut observers = BitMask64::EMPTY;
        for (actor, player) in self.players.iter() {
            let known = |p: PlotId| player.discovered.contains(p.index());
            if c.districts
                .iter()
                .any(|&d| self.districts.get(d).is_some_and(|d| known(d.plot)))
                || c.wonder_districts.iter().any(|&(_, p)| known(p))
            {
                observers.insert(actor.index());
            }
        }
        let target = &mut self.derived_mut().war_targets[id.index()];
        target.observers = observers;
        target.pending = observers;
    }

    pub(super) fn player_output(&mut self, id: PlayerId) {
        if let Some(p) = self.players().get(id) {
            for city in p.cities.clone() {
                self.refresh_output(city);
            }
        }
    }

    pub(super) fn refresh_regional(&mut self, id: CityId) {
        let Some(city) = self.cities().get(id) else {
            return;
        };
        let Some(parts) = self.derived().parts[id.index()].as_ref() else {
            return;
        };
        let y = regional::yields(self, city, parts.plant_copy);
        let a = regional::amenities(self, city);
        let diff = a - parts.regional_amenities;
        if diff != 0 || parts.regional != y {
            let p = Arc::make_mut(self.derived_mut().parts[id.index()].as_mut().unwrap());
            p.regional = y;
            p.regional_amenities = a;
            p.amenities.non_luxury += diff;
            self.refresh_output(id);
            self.touch_city(id);
        }
    }

    /// Maintain the two directions of the power plant and factory footprint.
    /// Lost recipients must drop the source even if its district is gone.
    pub(super) fn regional_source(&mut self, id: CityId) {
        let targets = self
            .cities()
            .get(id)
            .map_or_else(Vec::new, |c| regional::recipients(self, c));
        let d = self.derived_mut();
        let cities = &mut d.recipients[id.index()];
        let mut affected = std::mem::take(cities);
        for &dest in &affected {
            d.providers[dest.index()].retain(|source| source.city != id);
        }
        for (dest, source) in targets {
            d.providers[dest.index()].push(source);
            if cities.last() != Some(&dest) {
                cities.push(dest);
                if !affected.contains(&dest) {
                    affected.push(dest);
                }
            }
        }
        for dest in affected {
            self.refresh_regional(dest);
        }
    }

    pub(super) fn local_income(&mut self, id: CityId) {
        self.refresh_city_totals(id, false);
    }

    pub(super) fn queue_changed(&mut self, id: CityId) {
        self.update_loyalty_pressure(id);
        let Some(c) = self.cities().get(id) else {
            return;
        };
        let Some(parts) = &self.derived().parts[id.index()] else {
            return;
        };
        let project_power = c.powered_by_project(self.rules());
        let power_changed = parts.project_power != project_power;
        let amount = c
            .district_activity(self.rules())
            .map_or(0, |a| i32::from(a.amenities));
        let diff = amount - parts.project_amenities;
        if diff != 0 || power_changed {
            let p = Arc::make_mut(self.derived_mut().parts[id.index()].as_mut().unwrap());
            p.project_power = project_power;
            p.project_amenities = amount;
            p.amenities.non_luxury += diff;
        }
        if power_changed {
            self.power_changed(id);
        }
        self.refresh_output(id);
        self.touch_city(id);
    }

    pub(super) fn change_luxury_amenities(&mut self, id: CityId, diff: i32) {
        if diff != 0
            && let Some(parts) = &mut self.derived_mut().parts[id.index()]
        {
            Arc::make_mut(parts).amenities.luxury += diff;
            self.refresh_output(id);
        }
    }

    pub(super) fn change_amenities(&mut self, id: CityId, diff: i32) {
        if diff != 0
            && let Some(parts) = &mut self.derived_mut().parts[id.index()]
        {
            Arc::make_mut(parts).amenities.non_luxury += diff;
            self.refresh_output(id);
        }
    }

    pub(super) fn garrison_changed(&mut self, plot: PlotId) {
        if plot.is_some()
            && let Some(d) = self
                .board()
                .district(plot)
                .and_then(|id| self.districts().get(id))
            && d.max_hp > 0
        {
            self.retainer_changed(d.city);
        }
    }

    // Policy and suzerain grants stack with the existing building, plot
    // and regional contributions. Their requirements are city-local.
    pub(super) fn city_grants_changed(&mut self, id: CityId) {
        use c6_rules::{Channel, TargetKind};
        let ctx = crate::modifiers::Evaluation::for_city(self, id);
        let flat = ctx.city_flat_yields().0;
        let amenities = ctx.sum_i32(TargetKind::City, Channel::Amenities);
        let garrison = ctx.sum_i32(TargetKind::City, Channel::GarrisonAmenities);
        let Some(parts) = &mut self.derived_mut().parts[id.index()] else {
            return;
        };
        if (flat, amenities, garrison)
            != (parts.flat, parts.amenity_grants, parts.garrison_amenities)
        {
            let p = Arc::make_mut(parts);
            p.amenities.non_luxury +=
                amenities - p.amenity_grants + garrison - p.garrison_amenities;
            p.amenity_grants = amenities;
            p.garrison_amenities = garrison;
            p.flat = flat;
            self.refresh_output(id);
        }
    }

    pub(super) fn retainer_changed(&mut self, id: CityId) {
        let Some(Some(parts)) = self.derived().parts.get(id.index()) else {
            return;
        };
        let next = crate::modifiers::Evaluation::for_city(self, id).sum_i32(
            c6_rules::TargetKind::City,
            c6_rules::Channel::GarrisonAmenities,
        );
        if next != parts.garrison_amenities {
            let p = Arc::make_mut(self.derived_mut().parts[id.index()].as_mut().unwrap());
            p.amenities.non_luxury += next - p.garrison_amenities;
            p.garrison_amenities = next;
            self.refresh_output(id);
        }
    }

    pub(super) fn works_changed(&mut self, id: CityId) {
        self.update_loyalty_pressure(id);
        let Some(city) = self.cities().get(id) else {
            return;
        };
        // Theming and duplicate artists affect other slots. Products
        // can change the city's yield percentages even at equal flat yields.
        let works = crate::progression::works::owner_output(self, city).0;
        if let Some(parts) = &mut self.derived_mut().parts[id.index()] {
            Arc::make_mut(parts).works = works;
            self.refresh_output(id);
        }
        self.touch_city(id);
    }

    pub(super) fn power_changed(&mut self, id: CityId) {
        self.touch_city(id);
        let Some(city) = self.cities().get(id) else {
            return;
        };
        let powered = economy::power::fully_powered(self, city);
        let Some(parts) = &mut self.derived_mut().parts[id.index()] else {
            return;
        };
        if parts.powered == powered {
            return;
        }
        let p = Arc::make_mut(parts);
        p.powered = powered;
        p.amenities.non_luxury += if powered {
            p.powered_amenities
        } else {
            -p.powered_amenities
        };
        self.refresh_output(id);
        for dest in self.derived().recipients[id.index()].clone() {
            self.refresh_regional(dest);
        }
    }

    pub(super) fn regional_power(&mut self, id: CityId) {
        for dest in self.derived().recipients[id.index()].clone() {
            if dest != id {
                self.refresh_regional(dest);
            }
        }
    }

    fn refresh_envoys(&mut self, id: PlayerId) {
        let schedule = Arc::new(envoys::Schedule::new(self, id));
        let d = self.derived_mut();
        if d.envoys.len() <= id.index() {
            d.envoys.resize_with(id.index() + 1, Default::default);
        }
        if schedule != d.envoys[id.index()] {
            d.envoys[id.index()] = schedule;
            self.player_output(id);
        }
    }

    fn refresh_income(&mut self) {
        for i in 0..self.players().slot_count() {
            self.refresh_envoys(PlayerId::from_index(i));
        }
        for i in 0..self.cities().slot_count() {
            self.regional_source(CityId::from_index(i));
        }
        for i in 0..self.cities().slot_count() {
            let id = CityId::from_index(i);
            self.reprice_structures(id);
            self.refresh_route_total(id);
        }
    }

    fn refresh_owned_tiles(&mut self) {
        let plots: Vec<_> = (0..self.board().plot_count())
            .map(PlotId::from_index)
            .filter(|&p| self.board().owner(p).is_some())
            .collect();
        self.refresh_appeal(&plots);
        self.tile_output(&plots);
    }

    pub(super) fn unlink_city(&mut self, id: CityId) {
        self.update_loyalty_pressure(id);
        self.regional_source(id);
        let d = self.derived_mut();
        d.loyalty[id.index()] = Default::default();
        d.floods.remove_origin(id);
        d.work_areas[id.index()] = WorkArea::default();
        d.renewable_sites[id.index()].clear();
        d.frontiers[id.index()].clear();
        d.structures[id.index()] = Default::default();
        d.parts[id.index()] = None;
        d.assignments[id.index()] = None;
        d.war_targets[id.index()] = WarTarget::default();
        for link in std::mem::take(&mut d.neighbors[id.index()]) {
            d.neighbors[link.city.index()].retain(|l| l.city != id);
        }
        for source in std::mem::take(&mut d.providers[id.index()]) {
            d.recipients[source.city.index()].retain(|&cid| cid != id);
        }
        self.city_tables(id);
    }

    // The center and its three clockwise rings are fixed for a city's
    // lifetime. Ownership and working rights are checked by each caller.
    pub(crate) fn city_plots(&self, id: CityId) -> impl Iterator<Item = PlotId> + '_ {
        self.derived().work_areas[id.index()].plots.iter().copied()
    }

    pub(crate) fn land_income(&self, id: CityId) -> &economy::LandIncome {
        &self.derived().work_areas[id.index()].land
    }

    pub(crate) fn improvement_housing(&self, id: CityId) -> i32 {
        self.derived().work_areas[id.index()].housing
    }

    pub(crate) fn job_sites(&self, id: CityId) -> impl Iterator<Item = PlotId> + '_ {
        let area = &self.derived().work_areas[id.index()];
        area.jobs.iter_ones().map(|i| area.plots[i])
    }

    // Keep the working-ring order for RecordTourism ties. Technology,
    // appeal, pillage and local percentages are read at settlement.
    pub(crate) fn tourism_sites(&self, id: CityId) -> impl Iterator<Item = PlotId> + '_ {
        let area = &self.derived().work_areas[id.index()];
        area.tourism.iter_ones().map(|i| area.plots[i])
    }

    fn renewable_site(&mut self, id: CityId, p: PlotId, add: bool) {
        let plots = &mut self.derived_mut().renewable_sites[id.index()];
        if add {
            plots.push(p);
        } else {
            plots.retain(|&q| q != p);
        }
    }

    pub(super) fn update_loyalty_pressure(&mut self, id: CityId) {
        let next = self.cities().get(id).map(|c| PressureSource::of(self, c));
        let Some(row) = self.derived().loyalty.get(id.index()) else {
            return;
        };
        if row.outgoing == next {
            return;
        }
        let d = self.derived_mut();
        let old = std::mem::replace(&mut d.loyalty[id.index()].outgoing, next);
        for &link in &d.neighbors[id.index()] {
            d.loyalty[link.city.index()].change(link, old, next);
        }
    }

    // Only the links between the two players change on contact, alliance
    // or tourism dominance. Growth never consults the diplomatic matrix.
    pub(super) fn pressure_between(&mut self, from: PlayerId, to: PlayerId) {
        if from == to || self.players().get(to).is_none() {
            return;
        }
        let Some(source) = self.players().get(from) else {
            return;
        };
        if source.cities.is_empty() || source.kind != super::PlayerKind::Major {
            return;
        }
        let side = Side::between(self, from, to);
        let d = Arc::make_mut(&mut self.derived.values);
        for &id in &self.players.get(from).unwrap().cities {
            let outgoing = d.loyalty[id.index()].outgoing;
            for link in &mut d.neighbors[id.index()] {
                if link.side != side && self.cities.get(link.city).unwrap().owner == to {
                    d.loyalty[link.city.index()].redirect(link, side, outgoing);
                }
            }
        }
    }

    pub(super) fn pressure_relations(&mut self, a: PlayerId, b: PlayerId) {
        self.pressure_between(a, b);
        self.pressure_between(b, a);
    }

    // A change of ownership affects both directions, including a former
    // domestic neighbor that now contributes foreign pressure.
    pub(super) fn redirect_pressure(&mut self, id: CityId) {
        let owner = self.cities().get(id).unwrap().owner;
        for i in 0..self.derived().neighbors[id.index()].len() {
            let other = self.derived().neighbors[id.index()][i].city;
            if other == id {
                continue;
            }
            let player = self.cities().get(other).unwrap().owner;
            let out = Side::between(self, owner, player);
            let back = Side::between(self, player, owner);
            let d = self.derived_mut();
            let source = d.loyalty[id.index()].outgoing;
            let reverse = d.loyalty[other.index()].outgoing;
            d.loyalty[other.index()].redirect(&mut d.neighbors[id.index()][i], out, source);
            let link = d.neighbors[other.index()]
                .iter_mut()
                .find(|l| l.city == id)
                .unwrap();
            d.loyalty[id.index()].redirect(link, back, reverse);
        }
    }

    pub(super) fn empire_pressure(&mut self, owner: PlayerId) {
        let Some(p) = self.players().get(owner) else {
            return;
        };
        for id in p.cities.clone() {
            self.update_loyalty_pressure(id);
        }
    }

    pub(super) fn capital_pressure(&mut self, owner: PlayerId, old: CityId, new: CityId) {
        if old == new {
            return;
        }
        if old.is_none() || new.is_none() {
            // A player with no capital loses the age bonus in every city.
            self.empire_pressure(owner);
        } else {
            self.update_loyalty_pressure(old);
            self.update_loyalty_pressure(new);
        }
    }

    pub(super) fn link_city(&mut self, id: CityId) {
        self.size_cities();
        let city = self.cities().get(id).unwrap();
        let mut nearby = crate::diplomacy::loyalty::nearby(self, city);
        let owner = city.owner;
        let plot = city.plot;
        for &link in &nearby {
            let other = link.city;
            let center = self.cities().get(other).unwrap();
            let side = Side::between(self, center.owner, owner);
            // Keep both directions in IterateNeighbors order for Free City
            // claimants and city-state pressure. Only ties need a ring walk.
            let slot = self.derived().neighbors[other.index()].partition_point(|n| {
                if n.distance != link.distance {
                    return n.distance < link.distance;
                }
                let prior = self.cities().get(n.city).unwrap().plot;
                self.board()
                    .geometry()
                    .neighborhood(center.plot, u16::from(link.distance))
                    .find(|&p| p == plot || p == prior)
                    == Some(prior)
            });
            let reverse = Neighbor {
                city: id,
                side,
                ..link
            };
            let d = self.derived_mut();
            d.neighbors[other.index()].insert(slot, reverse);
            let source = d.loyalty[other.index()].outgoing;
            d.loyalty[id.index()].change(reverse, None, source);
        }
        // The new center has yet to be assigned on the board.
        nearby.insert(0, Neighbor::new(id, 0, Side::Domestic));
        self.derived_mut().neighbors[id.index()] = nearby;
        self.update_loyalty_pressure(id);
    }

    fn size_cities(&mut self) {
        let count = self.cities().slot_count();
        let d = Arc::make_mut(&mut self.derived.values);
        for i in d.work_areas.len()..count {
            let plots = self
                .cities
                .get(CityId::from_index(i))
                .map(|c| self.board.geometry().city_plots(c.plot).collect())
                .unwrap_or_default();
            d.work_areas.push(WorkArea {
                plots,
                ..WorkArea::default()
            });
        }
        d.advance();
        d.city_tick.resize(count, 0);
        d.renewable_sites.resize_with(count, Vec::new);
        d.structures.resize_with(count, Default::default);
        d.parts.resize(count, None);
        d.assignments.resize(count, None);
        d.war_targets.resize_with(count, WarTarget::default);
        d.providers.resize_with(count, Vec::new);
        d.recipients.resize_with(count, Vec::new);
        d.neighbors.resize_with(count, Vec::new);
        d.loyalty.resize_with(count, Default::default);
        d.frontiers.resize_with(count, Vec::new);
    }

    fn border_candidate(&mut self, city: CityId, plot: PlotId) {
        let mut frontier = std::mem::take(&mut self.derived_mut().frontiers[city.index()]);
        economy::borders::update(self, city, plot, &mut frontier);
        self.derived_mut().frontiers[city.index()] = frontier;
    }

    // A neutral tile can be contested by more than one city. Only
    // adjacent owners can have an entry for it.
    pub(super) fn border_plot(&mut self, plot: PlotId) {
        let mut adjacent = [CityId::NONE; 6];
        let mut len = 0;
        for n in self
            .board
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if let Some(city) = self.board.city_owner(n)
                && !adjacent[..len].contains(&city)
            {
                adjacent[len] = city;
                len += 1;
                self.border_candidate(city, plot);
            }
        }
    }

    pub(super) fn border_changed(&mut self, plot: PlotId, former: Option<CityId>) {
        self.border_plot(plot);
        let owner = self.board.city_owner(plot);
        if owner != former && self.tile(plot).renewable {
            if let Some(old) = former {
                self.renewable_site(old, plot, false);
            }
            if let Some(new) = owner {
                self.renewable_site(new, plot, true);
            }
        }
        if owner != former {
            let housing = self.tile(plot).housing;
            let site = self.tile(plot).site;
            if housing != 0 || site != economy::Site::default() {
                let rules = self.rules();
                if let Some(old) = former.filter(|&id| self.cities.get(id).is_some()) {
                    let area = &mut self.derived_mut().work_areas[old.index()];
                    area.housing -= housing;
                    area.land.change(rules, site, -1);
                }
                if let Some(new) = owner {
                    let area = &mut self.derived_mut().work_areas[new.index()];
                    area.housing += housing;
                    area.land.change(rules, site, 1);
                }
            }
            let jobs = self.tile(plot).jobs().is_some();
            let tourism = self.tile(plot).tourism_site;
            if jobs || tourism {
                if let Some(old) = former {
                    self.update_work_area(old, plot, jobs.then_some(false), false);
                }
                if let Some(new) = owner {
                    self.update_work_area(new, plot, jobs.then_some(true), tourism);
                }
            }
        }
        for n in self
            .board
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if self.board.owner(n).is_none() {
                if let Some(id) = former.filter(|&id| Some(id) != owner) {
                    self.border_candidate(id, n);
                }
                if let Some(id) = owner {
                    self.border_candidate(id, n);
                }
            }
        }
    }

    fn init_cities(&mut self) {
        self.size_cities();
        let count = self.cities().slot_count();
        self.refresh_all_effects();
        self.refresh_owned_tiles();
        for i in 0..self.board.plot_count() {
            let p = PlotId::from_index(i);
            if self.board.owner(p).is_none() {
                self.border_plot(p);
            }
        }
        self.refresh_income();
        for i in 0..count {
            let id = CityId::from_index(i);
            let neighbors = self
                .cities()
                .get(id)
                .map(|c| crate::diplomacy::loyalty::nearby(self, c))
                .unwrap_or_default();
            self.derived_mut().neighbors[i] = neighbors;
            self.update_loyalty_pressure(id);
            self.war_sites_changed(id);
        }
    }

    pub(super) fn change_sources(
        &mut self,
        id: PlayerId,
        changes: impl Iterator<Item = (&'static c6_rules::CompiledModifier, bool)>,
    ) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.change_sources(self, id, changes);
        self.derived_mut().effects = effects;
    }

    pub(super) fn player_effects_changed(
        &mut self,
        id: PlayerId,
        edit: c6_rules::modifier::CityChange,
    ) {
        if id.is_none() {
            return;
        }
        self.touch_player(id);
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.change_player(self, id, edit);
        self.derived_mut().effects = effects;
    }

    pub(super) fn player_tables(&mut self, id: PlayerId) {
        if id.is_none() {
            return;
        }
        self.touch_player(id);
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.refresh_player(self, id);
        self.derived_mut().effects = effects;
    }

    pub(super) fn player_trade(&mut self, id: PlayerId) {
        self.reprice_routes(|a, b| a.id == id || b.id == id);
    }

    pub(super) fn reprice_routes(
        &mut self,
        affected: impl Fn(&super::Player, &super::Player) -> bool,
    ) {
        let mut cities = Vec::new();
        for (_, r) in self.trade_routes().iter() {
            let owner = |city| self.players().get(self.cities().get(city)?.owner);
            if let (Some(a), Some(b)) = (owner(r.origin), owner(r.destination))
                && affected(a, b)
            {
                cities.extend([r.origin, r.destination]);
            }
        }
        cities.sort_unstable();
        cities.dedup();
        for city in cities {
            self.refresh_route_total(city);
        }
    }

    pub(super) fn owned_yields(&mut self, cities: &[CityId]) {
        let mut plots = Vec::new();
        for &id in cities {
            if let Some(c) = self.cities().get(id) {
                self.mark_territory(&mut plots, c);
            }
        }
        plots.sort_unstable();
        plots.dedup();
        self.refresh_appeal(&plots);
        self.plot_income(plots.into_iter(), cities, true, true);
    }

    pub(super) fn regional_reach(&mut self, id: PlayerId) {
        let Some(p) = self.players().get(id) else {
            return;
        };
        for city in p.cities.clone() {
            if !self.derived().recipients[city.index()].is_empty()
                || self.cities().get(city).is_some_and(|c| {
                    c.buildings
                        .iter_ones()
                        .any(|i| self.rules().buildings[i].regional.is_some())
                })
            {
                self.regional_source(city);
            }
        }
    }

    pub(super) fn refresh_territory(&mut self, mut plots: Vec<PlotId>, cities: &[CityId]) {
        plots.sort_unstable();
        plots.dedup();
        self.refresh_appeal(&plots);
        self.plot_income(plots.into_iter(), cities, true, false);
    }

    pub(super) fn plot_income(
        &mut self,
        plots: impl Iterator<Item = PlotId>,
        cities: &[CityId],
        structural: bool,
        empire: bool,
    ) {
        // Structural edits can change fixed output independently of jobs
        // (e.g. an aqueduct's geothermal amenity across the border).
        let mut affected: Vec<_> = cities.iter().map(|&id| (id, true)).collect();
        let mut sites = std::mem::take(&mut self.derived_mut().structures);
        for p in plots {
            if self.board().owner(p).is_none() {
                continue;
            }
            let tile = economy::TileDerived::build(self, p);
            let old = self.tile(p);
            let changed = tile != *old;
            let site_changed = tile.site != old.site;
            let worked = changed && self.install_tile(p, tile);
            let Some(id) = self.board().city_owner(p) else {
                continue;
            };
            if (!structural && !changed) || (empire && cities.contains(&id)) {
                continue;
            }
            let Some(c) = self.cities().get(id) else {
                continue;
            };
            let fixed = site_changed
                || p == c.plot
                || self.board().district(p).is_some()
                || (structural
                    && (self.board().wonder(p).is_some()
                        || self
                            .board()
                            .improvement(p)
                            .is_some_and(|k| self.rules().improvement(k).water_amenity)));
            if let Some(d) = self
                .board()
                .district(p)
                .and_then(|i| self.districts().get(i))
                && d.city == id
            {
                Arc::make_mut(&mut sites[id.index()]).district(self, c, d);
            }
            if cities.contains(&id) {
                continue;
            }
            if changed {
                self.touch_city(id);
            }
            if !fixed && !worked {
                continue;
            }
            if let Some((_, full)) = affected.iter_mut().find(|(other, _)| *other == id) {
                *full |= fixed;
            } else {
                affected.push((id, fixed));
            }
        }
        self.derived_mut().structures = sites;
        for (city, full) in affected {
            if empire && cities.contains(&city) {
                self.reprice_structures(city);
            } else if full {
                self.local_income(city);
            } else {
                self.refresh_output(city);
            }
        }
    }

    fn mark_territory(&self, plots: &mut Vec<PlotId>, c: &super::City) {
        for &p in &c.territory {
            plots.push(p);
            for n in self
                .board()
                .geometry()
                .neighbors_raw(p)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if self.board().city_owner(n) != Some(c.id) && self.board().owner(n).is_some() {
                    plots.push(n);
                }
            }
        }
    }

    pub(super) fn loyalty_modifiers(&mut self, city: CityId, old: i16, new: i16) {
        self.derived_mut().effects.change_loyalty(city, old, new);
    }

    pub(super) fn city_tables(&mut self, id: CityId) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        effects.refresh_city(self, id);
        self.derived_mut().effects = effects;
    }

    pub(super) fn city_effects_changed(
        &mut self,
        cities: &[CityId],
        edit: c6_rules::modifier::CityChange,
    ) {
        let mut effects = std::mem::take(&mut self.derived_mut().effects);
        for &id in cities {
            effects.change_city(self, id, edit);
        }
        self.derived_mut().effects = effects;
    }

    pub(super) fn refresh_workers(&mut self, id: CityId) {
        self.touch_city(id);
        let Some(c) = self.cities().get(id) else {
            return;
        };
        let y = economy::worked(self, c, &c.worked_plots);
        if let Some(parts) = &mut self.derived_mut().parts[id.index()] {
            Arc::make_mut(parts).worked = y;
            self.refresh_output(id);
        }
    }

    pub(crate) fn centers_near(&self, p: PlotId, radius: u16) -> Vec<CityId> {
        let mut centers = Vec::new();
        for q in self.board().geometry().neighborhood(p, radius) {
            if let Some((id, _)) = self.city_at_plot(q)
                && !centers.contains(&id)
            {
                centers.push(id);
            }
        }
        centers
    }

    pub(super) fn weather_yields(&mut self, plots: &[PlotId]) {
        for &p in plots {
            if p.is_some() {
                self.touch_plot(p);
                if self.board.owner(p).is_none() {
                    self.border_plot(p);
                }
            }
        }
        self.plot_income(
            plots.iter().copied().filter_map(PlotId::into_option),
            &[],
            false,
            false,
        );
    }

    pub(super) fn preserve_city_appeal(&mut self, site: CityId) {
        let Some(city) = self.cities().get(site) else {
            return;
        };
        let mut plots = Vec::new();
        self.mark_territory(&mut plots, city);
        plots.sort_unstable();
        plots.dedup();
        for p in plots {
            let value = self.tile(p).appeal;
            if !self.board.recorded_appeal.iter().any(|&(q, _)| q == p)
                && value != crate::progression::parks::calculate_appeal(self, p)
            {
                self.board.recorded_appeal.push((p, value));
            }
        }
    }

    pub(super) fn refresh_nearby_yields(&mut self, p: PlotId) {
        let plots = self.nearby_tiles(p);
        self.refresh_territory(plots, self.board().city_owner(p).as_slice());
    }

    /// An ordinary claim or improvement can change jobs and district
    /// adjacency without changing the city's buildings or amenities.
    pub(super) fn refresh_land_jobs(&mut self, p: PlotId, city: CityId) {
        self.touch_city(city);
        let mut plots = self.nearby_tiles(p);
        plots.sort_unstable();
        plots.dedup();
        // Public Transport reads Neighborhood appeal independently of
        // adjacency, so a district appeal change needs fixed output too.
        let district_changed = self.refresh_appeal(&plots);
        self.plot_income(plots.into_iter(), &[], district_changed, false);
    }

    fn nearby_tiles(&mut self, p: PlotId) -> Vec<PlotId> {
        // During map generation there is no territory to update.
        if self.cities().slot_count() == 0 {
            return Vec::new();
        }
        if self.board.owner(p).is_none() {
            self.border_plot(p);
        }
        let b = &mut self.board;
        b.recorded_appeal
            .retain(|&(q, _)| b.geometry.distance(p, q) > 1);
        // Plot yields, district adjacency and appeal read immediate neighbors.
        // NearWonder is a city effect handled by wonder_changed. NearHolySite
        // is evaluated at combat time and contributes no cached plot yields.
        let mut plots: Vec<_> = self
            .board()
            .geometry()
            .neighborhood(p, 1)
            .filter(|&q| self.board().owner(q).is_some())
            .collect();
        // Bull Moose grants city-wide appeal only while the parks contribute
        // positive tourism. Any one of the four plots can change that test.
        for park in self.parks() {
            if park
                .plots
                .iter()
                .any(|&q| self.board().geometry().distance(p, q) <= 1)
                && let Some(city) = self.cities().get(park.city)
            {
                plots.extend_from_slice(&city.territory);
            }
        }
        plots
    }

    pub(super) fn refresh_era_yields(&mut self) {
        let r = self.rules();
        let affected: Vec<_> = self
            .cities()
            .iter()
            .flat_map(|(id, c)| {
                c.buildings.iter_ones().filter_map(move |i| {
                    let def = &r.buildings[i];
                    (def.faith_per_era != 0).then_some((id, def.kind))
                })
            })
            .collect();
        for (id, kind) in affected {
            self.building_income(id, kind);
        }
    }
    // The lead is independent of peace, alliances and Congress. Keep those
    // checks at the point of use, including while a war or levy is changing.
    pub(super) fn count_envoys(&self, minor: PlayerId) -> EnvoyLead {
        let mut lead = EnvoyLead::default();
        for (id, p) in self.players().iter() {
            if !p.alive || p.kind != super::PlayerKind::Major {
                continue;
            }
            let n = self.effective_envoys(id, minor);
            if n > lead.most {
                lead.most = n;
                lead.patron = (n >= 3).then_some(id);
            } else if n == lead.most {
                lead.patron = None;
            }
        }
        lead
    }

    pub(super) fn update_envoy_lead(&mut self, id: PlayerId) {
        if let Some(p) = self.players().get(id)
            && p.kind == super::PlayerKind::CityState
        {
            let mut lead = self.count_envoys(id);
            if !p.alive {
                lead.patron = None;
            }
            self.derived_mut().envoy_leads[id.index()] = lead;
        }
    }

    pub(super) fn index_minor(&mut self, id: PlayerId, previous: Option<c6_rules::CityState>) {
        let n = self.players().slot_count();
        let p = self.players().get(id).unwrap();
        let identity = (p.kind == super::PlayerKind::CityState)
            .then_some(p.city_state)
            .flatten();
        let d = self.derived_mut();
        d.envoy_leads.resize(n, EnvoyLead::default());
        if let Some(old) = previous {
            d.named_minors[old as usize].remove(id.index());
        }
        if let Some(kind) = identity {
            d.named_minors[kind as usize].insert(id.index());
        }
        self.update_envoy_lead(id);
    }

    pub(super) fn envoy_thresholds(&mut self, sender: PlayerId) {
        self.touch_player(sender);
        self.refresh_envoys(sender);
    }

    pub(super) fn dominant_trade(&mut self, owner: PlayerId, partner: PlayerId) {
        let Some(p) = self.players().get(owner) else {
            return;
        };
        for origin in p.cities.clone() {
            if self.city_sends_trade_to(origin, partner) {
                self.refresh_route_total(origin);
            }
        }
    }

    pub(super) fn refresh_route_total(&mut self, city: CityId) {
        if self.derived().trade.at(city).is_empty() {
            return;
        }
        let income = economy::trade::city_income(self, city);
        if self.derived().trade.total(city) != income {
            self.derived_mut().trade.record(city, income);
            self.refresh_output(city);
        }
        self.touch_city(city);
    }
    fn refresh_endpoints(&mut self, origin: CityId, destination: CityId) {
        // Singapore's distinct trading partners affect the origin's
        // flat production independently of the route income itself.
        if let Some(city) = self.cities().get(origin)
            && self.has_city_state_bonus(city.owner, c6_rules::CityState::Singapore)
        {
            self.local_income(origin);
        }
        for city in [origin, destination] {
            if self.derived().trade.at(city).is_empty() {
                // Removing the last route also removed its stored total.
                self.refresh_output(city);
            } else {
                self.refresh_route_total(city);
            }
        }
    }
    pub(super) fn refresh_city_trade(&mut self, city: CityId) {
        let partners: Vec<_> = self
            .routes_at(city)
            .map(|r| {
                if city == r.origin {
                    r.destination
                } else {
                    r.origin
                }
            })
            .collect();
        self.refresh_route_total(city);
        for partner in partners {
            self.refresh_route_total(partner);
        }
    }
    pub(super) fn refresh_crossings(&mut self, plot: PlotId) {
        let origins: Vec<_> = self
            .derived()
            .trade
            .crossing(plot)
            .iter()
            .filter_map(|&id| self.trade_routes().get(id).map(|r| r.origin))
            .collect();
        for origin in origins {
            self.refresh_route_total(origin);
        }
    }
    pub(super) fn add_route_income(&mut self, id: c6_core::TradeRouteId) {
        let route = self.trade_routes.get(id).unwrap();
        let (owner, origin, destination) = (route.owner, route.origin, route.destination);
        Arc::make_mut(&mut self.derived.values)
            .trade
            .register(id, route);
        self.touch_player(owner);
        self.refresh_endpoints(origin, destination);
    }
    pub(super) fn remove_route_income(
        &mut self,
        id: c6_core::TradeRouteId,
        route: &super::TradeRoute,
    ) {
        self.derived_mut().trade.remove(id, route);
        self.touch_player(route.owner);
        self.refresh_endpoints(route.origin, route.destination);
    }
    pub(super) fn refresh_posts(&mut self, city: CityId, player: PlayerId) {
        if let Some(c) = self.cities().get(city) {
            let mut sites = vec![c.plot];
            for &id in &c.districts {
                if let Some(d) = self.districts().get(id)
                    && self.rules().district(d.kind).free_embark
                {
                    sites.push(d.plot);
                }
            }
            self.derived_mut().floods.post(player, city, &sites);
        }
        self.touch_city(city);
        if let Some(c) = self.cities().get(city) {
            self.refresh_crossings(c.plot);
        }
    }

    pub(super) fn update_map_tile(&mut self, p: PlotId) {
        let d = Arc::make_mut(&mut self.derived.values);
        d.touch_plot(p);
        d.economy = d.tick;
    }
    pub(super) fn refresh_hazard(&mut self, p: PlotId) {
        let damage = self.board.feature_danger(p, self.board.feature(p));
        let hazards = &mut self.derived_mut().hazards;
        hazards.retain(|&(q, _)| q != p);
        if damage != 0 {
            hazards.push((p, u16::from(damage)));
        }
    }

    // Region labels are replaced together during map generation. Later
    // discovery edits affect only one observer and one counter.
    pub(super) fn index_surveys(&mut self) {
        let counts = self
            .players
            .iter()
            .map(|(_, p)| self.survey_counts(p))
            .collect();
        self.derived_mut().surveyed = counts;
    }

    fn survey_counts(&self, player: &super::Player) -> Vec<u32> {
        if self.board.camp_regions.is_empty() {
            return Vec::new();
        }
        let mut counts = vec![0; self.board.camp_eligible.len() + 1];
        for i in player.discovered.iter_ones() {
            counts[usize::from(self.board.camp_regions[i])] += 1;
        }
        counts
    }

    pub(super) fn add_survey(&mut self, player: &super::Player) {
        let counts = self.survey_counts(player);
        self.derived_mut().surveyed.push(counts);
    }

    pub(super) fn trade_price_changed(&mut self, p: PlotId) {
        // Centers and canal crossings have a fixed cost regardless of roads.
        if self.city_at_plot(p).is_none() && !crate::movement::infrastructure::dual_domain(self, p)
        {
            let tile = economy::trade::Tile::at(self, p);
            let d = self.derived_mut();
            if d.trade_tiles[p.index()] != tile {
                Arc::make_mut(&mut d.trade_tiles)[p.index()] = tile;
                d.floods.price_changed(p);
            }
        }
    }

    pub(super) fn discovery_changed(&mut self, p: PlotId, viewer: PlayerId, discovered: bool) {
        let site = self
            .board
            .district(p)
            .and_then(|d| self.districts.get(d).map(|d| d.city))
            .or_else(|| self.board.wonder(p).and_then(|k| self.wonder_city(k)))
            .or_else(|| self.board.wonder_site(p).map(|site| site.city));
        if let Some(id) = site {
            if discovered {
                let target = &mut self.derived_mut().war_targets[id.index()];
                target.observers.insert(viewer.index());
                target.pending.insert(viewer.index());
            } else {
                self.war_sites_changed(id);
            }
        }
        let rules = self.rules();
        let d = Arc::make_mut(&mut self.derived.values);
        if let Some(&region) = self.board.camp_regions.get(p.index()) {
            let count = &mut d.surveyed[viewer.index()][usize::from(region)];
            if discovered {
                *count += 1;
            } else {
                *count -= 1;
            }
        }
        if self
            .players
            .get(viewer)
            .is_some_and(|p| p.kind == super::PlayerKind::Major)
        {
            d.floods.tile(&self.board, rules, p, Some(viewer), false);
        }
    }

    pub(super) fn trade_tile_changed(&mut self, p: PlotId) {
        let tile = economy::trade::Tile::at(self, p);
        let rules = self.rules();
        let d = Arc::make_mut(&mut self.derived.values);
        let old = d.trade_tiles[p.index()];
        // Transfers can change access and trading posts at an otherwise
        // identical station. Impassable plots can gain or lose tunnels.
        if tile == old && tile.is_some_and(|t| !t.station()) {
            return;
        }
        d.floods
            .tile(&self.board, rules, p, None, old.is_none() || tile.is_none());
        Arc::make_mut(&mut d.trade_tiles)[p.index()] = tile;
    }

    pub(super) fn resource_knowledge_changed(
        &mut self,
        viewer: PlayerId,
        plot: PlotId,
        old: crate::visibility::PlotKnowledge,
        new: crate::visibility::PlotKnowledge,
    ) {
        let plots = economy::adjacency::resource_dependents(self, viewer, plot, old, new);
        if plots == [PlotId::NONE; 7] {
            return;
        }
        self.plot_income(
            plots.into_iter().filter_map(PlotId::into_option),
            &[],
            false,
            false,
        );
    }

    pub(super) fn touch_plot(&mut self, p: PlotId) {
        if p.is_some() {
            self.derived_mut().touch_plot(p);
        }
    }
    pub(super) fn touch_player(&mut self, id: PlayerId) {
        if id.is_none() {
            return;
        }
        let count = self.players().slot_count();
        let d = self.derived_mut();
        d.tick += 1;
        d.player_tick.resize(count, 0);
        if let Some(t) = d.player_tick.get_mut(id.index()) {
            *t = d.tick;
        }
    }
    pub(super) fn touch_city(&mut self, id: CityId) {
        let d = self.derived_mut();
        d.tick += 1;
        if let Some(t) = d.city_tick.get_mut(id.index()) {
            *t = d.tick;
        }
    }
    pub(super) fn unlink_unit(&mut self, id: UnitId, plot: PlotId) {
        if plot.is_some() {
            let d = self.derived_mut();
            Arc::make_mut(&mut d.units).unlink_unit(id, plot);
            d.touch_plot(plot);
            self.garrison_changed(plot);
        }
    }
    pub(super) fn link_unit(&mut self, id: UnitId, plot: PlotId) {
        if plot.is_some() {
            let d = self.derived_mut();
            Arc::make_mut(&mut d.units).link_unit(id, plot);
            d.touch_plot(plot);
            self.garrison_changed(plot);
        }
    }

    pub(crate) fn tile(&self, p: PlotId) -> &crate::economy::TileDerived {
        &self.derived().tiles[p.index()]
    }
    /// Iterate units in order of arrival in O(k) time with zero allocations.
    #[inline]
    pub fn units_at(&self, plot: PlotId) -> impl Iterator<Item = UnitId> + '_ {
        let units = &self.derived().units;
        let mut cur = units.plot_unit_head[plot.index()];
        std::iter::from_fn(move || {
            let id = cur.into_option()?;
            cur = units.unit_next[id.index()];
            Some(id)
        })
    }

    #[inline]
    pub fn has_any_unit(&self, plot: PlotId) -> bool {
        self.derived().units.plot_unit_head[plot.index()].is_some()
    }

    #[inline]
    pub fn visible_units<'a>(&'a self, visible: &'a BitSet) -> impl Iterator<Item = UnitId> + 'a {
        self.derived()
            .units
            .occupied
            .intersection(visible)
            .flat_map(|i| self.units_at(PlotId::from_index(i)))
    }
}
#[derive(Clone, Default)]
struct UnitIndex {
    /// Doubly-linked intrusive list per plot for O(1) allocation-free unit spatial lookups.
    plot_unit_head: Vec<UnitId>,
    plot_unit_tail: Vec<UnitId>,
    occupied: BitSet,
    unit_prev: Vec<UnitId>,
    unit_next: Vec<UnitId>,
}
impl UnitIndex {
    fn new(state: &GameState) -> Self {
        let plot_count = state.board().plot_count();
        let unit_slots = state.units().slot_count();
        let mut rt = Self {
            plot_unit_head: vec![UnitId::NONE; plot_count],
            plot_unit_tail: vec![UnitId::NONE; plot_count],
            occupied: BitSet::new(plot_count),
            unit_prev: vec![UnitId::NONE; unit_slots],
            unit_next: vec![UnitId::NONE; unit_slots],
        };
        for (id, unit) in state.units().iter() {
            if !unit.plot.is_some() {
                continue;
            }
            // Only the cold rebuild can encounter a stack out of order.
            // Search this plot alone, keeping incremental appends O(1).
            let mut prev = rt.plot_unit_tail[unit.plot.index()];
            while prev.is_some() && state.arrival_order(prev) > state.arrival_order(id) {
                prev = rt.unit_prev[prev.index()];
            }
            rt.insert_after(id, unit.plot, prev);
        }
        rt
    }

    #[inline]
    fn ensure_unit_slot(&mut self, id: UnitId) {
        let idx = id.index();
        if idx >= self.unit_prev.len() {
            let new_len = (idx + 1).max(self.unit_prev.len() * 2).max(16);
            self.unit_prev.resize(new_len, UnitId::NONE);
            self.unit_next.resize(new_len, UnitId::NONE);
        }
    }

    #[inline]
    pub(crate) fn link_unit(&mut self, id: UnitId, plot: PlotId) {
        self.ensure_unit_slot(id);
        self.insert_after(id, plot, self.plot_unit_tail[plot.index()]);
    }

    #[inline]
    fn insert_after(&mut self, id: UnitId, plot: PlotId, prev: UnitId) {
        debug_assert_ne!(prev, id, "double-linking unit {id:?} onto {plot:?}");
        let next = if prev.is_some() {
            std::mem::replace(&mut self.unit_next[prev.index()], id)
        } else {
            std::mem::replace(&mut self.plot_unit_head[plot.index()], id)
        };
        self.unit_prev[id.index()] = prev;
        self.unit_next[id.index()] = next;
        if next.is_some() {
            self.unit_prev[next.index()] = id;
        } else {
            self.plot_unit_tail[plot.index()] = id;
        }
        self.occupied.insert(plot.index());
    }

    #[inline]
    pub(crate) fn unlink_unit(&mut self, id: UnitId, plot: PlotId) {
        let prev = self.unit_prev[id.index()];
        let next = self.unit_next[id.index()];
        if prev.is_some() {
            self.unit_next[prev.index()] = next;
        } else if self.plot_unit_head[plot.index()] == id {
            self.plot_unit_head[plot.index()] = next;
            if next.is_none() {
                self.occupied.remove(plot.index());
            }
        }
        if next.is_some() {
            self.unit_prev[next.index()] = prev;
        } else {
            self.plot_unit_tail[plot.index()] = prev;
        }
        self.unit_prev[id.index()] = UnitId::NONE;
        self.unit_next[id.index()] = UnitId::NONE;
    }
}

impl Cache {
    // Only war closes a foreign city or deactivates a trading post.
    pub(super) fn trade_war_changed(&mut self, a: PlayerId, b: PlayerId) {
        let d = Arc::make_mut(&mut self.values);
        d.floods.invalidate(a);
        d.floods.invalidate(b);
    }

    pub(super) fn relations(&mut self, a: PlayerId, b: PlayerId) {
        let d = Arc::make_mut(&mut self.values);
        d.advance();
        d.diplomacy = d.tick;
        for id in [a, b] {
            if let Some(t) = d.player_tick.get_mut(id.index()) {
                *t = d.tick;
            }
        }
    }
}
impl Derived {
    fn advance(&mut self) {
        self.tick += 1;
        self.economy = self.tick;
    }
    fn touch_plot(&mut self, p: PlotId) {
        self.tick += 1;
        self.tile_tick[p.index()] = self.tick;
        self.blocks[p.index() / 64] = self.tick;
    }
}

/// Opaque validation keys. Revisions are local to a fork and never serialized.
#[derive(Default)]
pub struct SightRevision {
    branch: u64,
    tick: u64,
    actor: Option<PlayerId>,
    visible: BitSet,
}

#[derive(PartialEq, Eq)]
pub struct EconomyRevision {
    branch: u64,
    turn: u32,
    player: u64,
    cities: Vec<(CityId, u64)>,
    surroundings: u64,
}

impl GameState {
    pub fn economy_revision(&self, player: &super::Player) -> EconomyRevision {
        let d = self.derived();
        EconomyRevision {
            branch: d.branch(),
            turn: self.turn(),
            player: d.player_tick[player.id.index()],
            cities: player
                .cities
                .iter()
                .map(|&id| (id, d.city_tick[id.index()]))
                .collect(),
            surroundings: d.economy,
        }
    }
    /// Return only current sightings and tiles on which sight was lost.
    /// A new observer or relationship requires a full replacement.
    pub fn sight_changes(
        &self,
        actor: PlayerId,
        last: &mut SightRevision,
        changes: &mut BitSet,
    ) -> bool {
        let d = self.derived();
        let visible = &self.players().get(actor).unwrap().visible;
        let reset = last.branch != d.branch()
            || last.actor != Some(actor)
            || last.tick < d.diplomacy
            || changes.len() != visible.len();
        if reset {
            changes.clone_from(visible);
            last.visible.clone_from(visible);
        } else {
            changes.clear();
            for p in d.changed_plots(last.tick) {
                if visible.contains(p.index()) {
                    changes.insert(p.index());
                }
            }
            last.visible.replace_diff(visible, |i| {
                changes.insert(i);
            });
        }
        last.tick = d.tick;
        last.branch = d.branch();
        last.actor = Some(actor);
        reset
    }
}
impl std::fmt::Debug for SightRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("SightRevision")
    }
}

#[test]
fn named_writes_match_a_fresh_snapshot_between_operations() {
    use crate::{SimRuntime, Simulator, economy, lifecycle};
    use c6_core::{BuildingKind, ImprovementKind, ResourceKind, UnitKind};
    let sim = Simulator::new_stock(Default::default()).unwrap();
    let mut state = sim.snapshot();
    let actor = PlayerId::new(0);
    let mut runtime = SimRuntime::setup();
    let mut w = state.world_mut(&mut runtime);
    let settler = *w
        .players()
        .get(actor)
        .unwrap()
        .units
        .iter()
        .find(|&&u| w.unit(u).kind == UnitKind::Settler)
        .unwrap();
    let center = lifecycle::can_found_city(w.state(), actor, settler).unwrap();
    let city = lifecycle::apply_found_city(&mut w, actor, settler, center, String::new());
    let plot = *w
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|&&p| p != center && w.board().is_passable_land(p))
        .unwrap();
    let check = |s: &GameState| {
        let mut fresh = s.clone();
        fresh.build_indexes();
        let snapshot = |s: &GameState| {
            let c = s.cities().get(city).unwrap();
            let player = s.players().get(actor).unwrap();
            (
                s.derived().parts[city.index()].as_ref().unwrap().amenities,
                economy::opening_yields(s, city),
                economy::city_housing(s, city),
                economy::power::free_power(s, c),
                *economy::luxuries::inventory(s, actor, false),
                economy::district_sites(s, c, player).collect::<Vec<_>>(),
                economy::wonder_sites(s, c, player).collect::<Vec<_>>(),
                c.territory
                    .iter()
                    .map(|&p| {
                        (
                            s.tile(p).adjacent_terrain,
                            s.tile(p).appeal,
                            economy::plot_yields(s, p, Some(actor)),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(s.derived().surveyed, fresh.derived().surveyed);
        assert_eq!(s.derived().trade_tiles, fresh.derived().trade_tiles);
        assert_eq!(s.derived().work_areas, fresh.derived().work_areas);
        assert_eq!(s.derived().structures, fresh.derived().structures);
        for (id, c) in s.cities().iter() {
            let expected = s.city_plots(id).filter(|&p| {
                p != c.plot && s.board().city_owner(p) == Some(id) && s.tile(p).jobs().is_some()
            });
            assert!(s.job_sites(id).eq(expected));
        }
        assert_eq!(
            s.derived().effects.pressure_governors,
            fresh.derived().effects.pressure_governors
        );
        assert_eq!(snapshot(s), snapshot(&fresh));
        for (id, p) in s.players().iter() {
            let stock = &s.derived().supply[id.index()];
            for (i, k) in s.rules().resource_order.iter().enumerate() {
                assert_eq!(
                    stock.active.contains(i),
                    stock.rows[1][k.index()] != Default::default()
                );
            }
            for bonus in [false, true] {
                assert_eq!(
                    s.derived().supply[id.index()].rows[usize::from(bonus)],
                    economy::luxuries::reference::count(s, p, bonus)
                );
            }
        }
    };
    check(w.state());
    w.grant_tech(actor, c6_core::TechKind::Mining);
    check(w.state());
    w.grant_tech(actor, c6_core::TechKind::Masonry);
    check(w.state());
    let original = w.state().clone();
    w.grant_tech(actor, c6_core::TechKind::Archery);
    w.set_route(plot, c6_core::RouteTier::Ancient);
    w.set_city_occupied(city, true);
    w.set_city_occupied(city, false);
    w.add_city_pressure_q8(city, c6_core::ReligionId::NONE, 256);
    w.reset_city_power(city, 0, 0);
    w.set_city_hp(city, 40);
    w.set_city_food(city, 300, 0);
    let before = original.derived();
    let after = w.state().derived();
    assert!(Arc::ptr_eq(
        before.parts[city.index()].as_ref().unwrap(),
        after.parts[city.index()].as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        &before.supply[actor.index()],
        &after.supply[actor.index()]
    ));
    assert!(Arc::ptr_eq(&before.tiles, &after.tiles));
    let terrain = w.board().terrain(plot);
    let hills = w.board().is_hills(plot);
    w.set_terrain(plot, Terrain::Mountain, false);
    check(w.state());
    w.build_improvement(plot, ImprovementKind::SkiResort, Some(actor));
    assert!(w.state().tourism_sites(city).any(|p| p == plot));
    check(w.state());
    w.remove_improvement(plot);
    assert!(!w.state().tourism_sites(city).any(|p| p == plot));
    w.set_terrain(plot, terrain, hills);
    check(w.state());
    // The outer rings supply renewable power even without worker slots.
    let outer = w
        .board()
        .geometry()
        .neighborhood(center, 5)
        .find(|&p| {
            w.board().geometry().distance(center, p) > 3
                && w.board().owner(p).is_none()
                && w.board().is_passable_land(p)
        })
        .unwrap();
    w.set_improvement(outer, ImprovementKind::SolarFarm);
    w.claim_plot_for_city(city, outer);
    let power = |s: &GameState| economy::power::free_power(s, s.cities().get(city).unwrap());
    assert!(power(w.state()) > 0);
    check(w.state());
    w.damage_improvement(outer);
    assert_eq!(power(w.state()), 0);
    w.reattach_improvement_power(outer);
    assert!(power(w.state()) > 0);
    check(w.state());
    w.remove_improvement(outer);
    assert_eq!(power(w.state()), 0);
    check(w.state());
    w.set_resource(plot, ResourceKind::Diamonds);
    w.build_improvement(plot, ImprovementKind::Mine, Some(actor));
    // Mines can convert culture to tourism once the player learns Flight.
    assert!(w.state().tourism_sites(city).any(|p| p == plot));
    check(w.state());
    w.set_city_worked_plots(city, vec![plot]);
    check(w.state());
    w.add_fertility(plot, c6_core::Yields::whole(1, 1, 0, 0, 0, 0));
    check(w.state());
    let known = w.players().get(actor).unwrap().techs;
    w.grant_tech(actor, c6_core::TechKind::Apprenticeship);
    check(w.state());
    w.set_techs(actor, known);
    check(w.state());
    w.set_resource(plot, ResourceKind::Iron);
    w.grant_tech(actor, c6_core::TechKind::BronzeWorking);
    check(w.state());
    w.set_resource(plot, ResourceKind::Diamonds);
    w.add_free_luxury(actor, ResourceKind::Diamonds, 2);
    check(w.state());
    w.set_free_luxuries(actor, Vec::new());
    check(w.state());
    w.damage_improvement(plot);
    check(w.state());
    let tiles = w.state().derived().tiles.clone();
    w.add_city_building(city, BuildingKind::Granary);
    assert!(Arc::ptr_eq(&tiles, &w.state().derived().tiles));
    check(w.state());
    w.pillage_building(city, BuildingKind::Granary);
    check(w.state());
    w.remove_city_building(city, BuildingKind::Granary);
    check(w.state());

    let base = economy::city_net_amenities(w.state(), city);
    let granted = w.cities().get(city).unwrap().luxury_amenities;
    w.set_city_luxury_amenities(city, granted + 2);
    w.set_city_park_amenities(city, 2);
    w.set_city_weariness_amenities(city, 1);
    w.set_treasury(actor, 0, 2);
    assert_eq!(economy::city_net_amenities(w.state(), city), base + 1);
    check(w.state());
    w.insert_city_order(
        city,
        0,
        crate::state::ProductionOrder {
            item: crate::state::ProductionItem::Project(c6_core::ProjectKind::Carnival),
            cost: 100,
            progress: 0,
            fraction: 0,
        },
    );
    assert_eq!(economy::city_net_amenities(w.state(), city), base + 2);
    check(w.state());
    w.clear_city_queue(city);
    w.set_treasury(actor, 0, 0);
    w.set_city_weariness_amenities(city, 0);
    w.set_city_luxury_amenities(city, granted);
    w.set_city_park_amenities(city, 0);
    assert_eq!(economy::city_net_amenities(w.state(), city), base);
    check(w.state());

    for loyalty in [75, 50, 25, 26, 51, 76, 100] {
        w.set_city_loyalty(city, loyalty);
        check(w.state());
    }
    w.set_city_project_yields_q8(city, [1, 255, 256, 257]);
    check(w.state());
    w.apply_city_production_salvage(city);
    check(w.state());

    w.set_leader(actor, Some(c6_rules::Leader::JohnCurtin));
    w.set_turn(20);
    let production = |s: &GameState| economy::opening_yields(s, city).production_q8;
    let ordinary = production(w.state());
    w.set_liberated_turn(actor, Some(20));
    assert!(production(w.state()) > ordinary);
    w.set_turn(30);
    assert!(production(w.state()) > ordinary);
    w.set_turn(31);
    assert_eq!(production(w.state()), ordinary);
    check(w.state());

    use crate::state::{ProductionItem, ProductionOrder};
    w.set_active_policies(actor, vec![c6_core::PolicyKind::FlowerPower]);
    let unit = ProductionItem::Unit(UnitKind::Warrior);
    let preview = economy::production_yield(w.state(), city, unit);
    assert!(preview < economy::city_yields(w.state(), city).production);
    w.insert_city_order(
        city,
        0,
        ProductionOrder {
            item: unit,
            cost: 100,
            progress: 0,
            fraction: 0,
        },
    );
    assert_eq!(economy::city_yields(w.state(), city).production, preview);
    let project = ProductionItem::Project(c6_core::ProjectKind::CampusResearchGrants);
    assert_eq!(economy::production_yield(w.state(), city, project), preview);
    check(w.state());
    use c6_core::PolicyKind::{Agoge, FlowerPower, GodKing, UrbanPlanning};
    for cards in [
        vec![Agoge, UrbanPlanning],
        vec![UrbanPlanning, GodKing],
        vec![GodKing, FlowerPower, Agoge],
    ] {
        w.set_active_policies(actor, cards);
        check(w.state());
    }
    w.clear_active_policies(actor);
    check(w.state());
    w.clear_city_queue(city);
    check(w.state());

    w.remove_improvement(plot);
    w.set_city_worked_plots(city, vec![]);
    let capital = w.cities().get(city).unwrap().districts[0];
    let mut campus = *w.state().districts().get(capital).unwrap();
    campus.kind = c6_core::DistrictKind::Campus;
    campus.plot = plot;
    let district = w.insert_district(campus);
    check(w.state());
    w.add_city_building(city, BuildingKind::Library);
    check(w.state());
    w.add_city_building(city, BuildingKind::ResearchLab);
    w.set_active_policies(actor, vec![c6_core::PolicyKind::ThirdAlternative]);
    check(w.state());
    w.set_active_policies(actor, vec![c6_core::PolicyKind::Rationalism]);
    for population in [14, 15, 16, 14] {
        w.set_city_population(city, population);
        check(w.state());
    }
    w.set_district_pillaged(district, true);
    check(w.state());
    w.set_district_pillaged(district, false);
    check(w.state());
    w.remove_city_building(city, BuildingKind::ResearchLab);
    w.remove_city_building(city, BuildingKind::Library);
    w.remove_district(district);
    check(w.state());

    // Nazca Lines affect even the city center, which has no worker.
    w.set_terrain(center, Terrain::Desert, false);
    w.set_improvement(plot, ImprovementKind::NazcaLine);
    let food = economy::city_yields(w.state(), city).food;
    w.grant_civic(actor, c6_core::CivicKind::CivilService);
    assert_eq!(economy::city_yields(w.state(), city).food, food + 100);
    check(w.state());
}

#[test]
fn open_air_museum_tracks_city_center_terrain() {
    use crate::state::{Board, City, PlayerKind};
    let mut state = GameState::new(
        Board::new(10, 10, false, Terrain::Grassland),
        Default::default(),
    );
    let mut runtime = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut runtime);
    let owner = w.add_player(
        String::new(),
        PlayerKind::Major,
        c6_core::GovernmentKind::Chiefdom,
    );
    let museum = PlotId::new(22);
    let mut city = City::new(owner, PlotId::new(21), 1);
    city.territory.extend([city.plot, museum]);
    w.insert_city(city);
    w.set_improvement(museum, c6_core::ImprovementKind::OpenAirMuseum);
    let culture = |state: &GameState| economy::plot_yields(state, museum, Some(owner)).culture;
    let before = culture(w.state());
    let site = PlotId::new(78);
    w.set_terrain(site, Terrain::Desert, false);
    let mut next = City::new(owner, site, 1);
    next.territory.push(site);
    let id = w.insert_city(next);
    assert_eq!(culture(w.state()), before + 200);
    w.remove_city(id);
    assert_eq!(culture(w.state()), before);
}
