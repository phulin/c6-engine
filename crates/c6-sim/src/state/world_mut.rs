use crate::state::reports::AllianceSight;
use crate::{SimRuntime, visibility};
use c6_core::BitMask64;
use std::sync::Arc;

mod air;
mod facts_ops;
mod grants;
mod grievances;
pub use grants::UnitGrants;
mod archaeology;
mod coast;
mod disasters;
pub mod escorts;
mod espionage;
mod first_impressions;
mod levy;
mod opinion;
mod orders;
mod pantheon;
mod player;
mod regions;
mod retaliation;
mod structures;
mod terrain;
mod trade;
mod tribes;
mod units;
mod victory;
mod war;
mod war_history;
use crate::state::air::Base;
use crate::state::{
    board::RememberedPlot,
    entities::{BarbarianCamp, City, District, Phase, Player, Religion, TradeRoute, Victory},
    game::{GameState, WonderStatus},
    reports::SightImprovement,
};
use c6_core::{
    CityId, Direction, DistrictId, EntityId, PlayerId, PlotId, ReligionId, RouteTier, StockRng,
    TradeRouteId, UnitId, WonderKind,
};
use c6_rules::Era;
pub use war::TeamSetupError;

/// A sight update can change fog and memory only.
pub struct SightEdit<'a> {
    pub kind: crate::state::PlayerKind,
    pub id: PlayerId,
    pub resources: crate::state::entities::ResourceVisibility,
    pub visible: &'a mut c6_core::BitSet,
    pub surveyed_without_resources: &'a mut c6_core::BitSet,
    pub discovered: &'a mut c6_core::BitSet,
    pub detection: &'a mut c6_core::BitSet,
    pub detection_offsets: &'a mut Vec<(PlotId, i32)>,
    pub remembered: &'a mut [RememberedPlot],
}

/// Dirty flags used by the simulation to reconcile an action.
#[derive(Default, Debug, Clone)]
pub(crate) struct Changes {
    pub eliminated: bool,
    pub supply_changed: bool,
    pub roster_changed: bool,
    pub diplomacy: c6_core::BitMask64,
}

pub struct WorldMut<'a> {
    state: &'a mut GameState,
    runtime: &'a mut SimRuntime,
    rules: &'a c6_rules::CompiledRules,
    patron_transitions: Vec<(PlayerId, Option<PlayerId>)>,
}

impl<'a> WorldMut<'a> {
    pub(super) fn new(
        state: &'a mut GameState,
        runtime: &'a mut SimRuntime,
        rules: &'a c6_rules::CompiledRules,
    ) -> Self {
        runtime.attach(state);
        Self {
            state,
            runtime,
            rules,
            patron_transitions: Vec::new(),
        }
    }
    pub fn rules(&self) -> &'a c6_rules::CompiledRules {
        self.rules
    }

    pub fn as_world(&self) -> crate::World<'_> {
        crate::World::from_parts(self.rules, self.state, self.runtime)
    }
    pub fn state(&self) -> &GameState {
        self.state
    }
    pub fn split(&mut self) -> (&GameState, &mut SimRuntime) {
        (self.state, self.runtime)
    }
    pub fn runtime(&self) -> &SimRuntime {
        self.runtime
    }
    pub fn runtime_mut(&mut self) -> &mut SimRuntime {
        self.runtime
    }
    pub fn board(&self) -> &crate::state::Board {
        self.state.board()
    }
    pub fn units(&self) -> &c6_core::EntityStore<UnitId, crate::state::Unit> {
        self.state.units()
    }
    pub fn cities(&self) -> &c6_core::EntityStore<CityId, City> {
        self.state.cities()
    }
    pub fn players(&self) -> &c6_core::EntityStore<PlayerId, Player> {
        self.state.players()
    }
    pub fn unit(&self, id: UnitId) -> &crate::state::Unit {
        self.units().get(id).expect("live unit")
    }

    pub(crate) fn weather_changed(&mut self, plots: &[PlotId]) {
        for &p in plots {
            self.state.refresh_plot(p);
        }
    }

    fn plot_changed(&mut self, plot: PlotId, routes: bool) {
        self.state.refresh_plot(plot);
        if routes {
            self.invalidate_waypoints();
        }
        self.runtime.changes.supply_changed = true;
        let (s, rt) = (&*self.state, &mut *self.runtime);
        if !rt.is_live() {
            return;
        }
        let r = self.rules;
        if let Some(map) = rt.map.get_mut()
            && map.stale(r, s, plot)
        {
            Arc::make_mut(map).refresh(r, s, &[plot]);
        }
        let mut viewers = BitMask64::EMPTY;
        for (pid, p) in s.players().iter() {
            if p.alive && p.visible.contains(plot.index()) {
                viewers.insert(pid.index());
            }
        }
        visibility::refresh_memory(self, viewers, &[plot]);
    }
    fn plot_sight(&mut self, plot: PlotId, before: [PlayerId; 2], after: [PlayerId; 2]) {
        if !self.runtime.is_live() {
            return;
        }
        for (old, new, added) in [(before, after, false), (after, before, true)] {
            for (owner, replacement) in old.into_iter().zip(new) {
                if owner.is_some() && owner != replacement {
                    visibility::units::ring(self, plot, owner, added);
                }
            }
        }
    }
    pub fn draw_gameplay(&mut self, bound: u32) -> u32 {
        self.state.rng.gameplay.below(bound)
    }
    pub fn draw_gameplay_index(&mut self, len: usize) -> usize {
        self.state.rng.gameplay.draw_index(len)
    }
    pub fn advance_gameplay(&mut self) {
        self.state.rng.gameplay.advance();
    }
    pub fn set_gameplay_rng(&mut self, rng: StockRng) {
        self.state.rng.gameplay = rng;
    }
    pub fn draw_map(&mut self, bound: u32) -> u32 {
        self.state.rng.map.below(bound)
    }
    pub fn draw_map_index(&mut self, len: usize) -> usize {
        self.state.rng.map.draw_index(len)
    }
    pub fn shuffle_map<T>(&mut self, values: &mut [T]) {
        self.state.rng.map.shuffle(values);
    }
    pub fn shuffle_map_table<T>(&mut self, values: &mut [T]) {
        self.state.rng.map.shuffle_table(values);
    }
    pub fn set_map_rng(&mut self, rng: StockRng) {
        self.state.rng.map = rng;
    }

    pub fn set_turn(&mut self, turn: u32) {
        if self.state.turn != turn {
            self.state.revived_this_turn = c6_core::BitMask64::EMPTY;
            self.state.fired_silos.clear();
            let mut expired = Vec::new();
            self.state.fallout.retain(|&(plot, until)| {
                if until <= turn {
                    expired.push(plot);
                }
                until > turn
            });
            for plot in expired {
                self.plot_changed(plot, true);
            }
        }
        self.state.turn = turn;
    }

    pub fn set_active_player(&mut self, player: PlayerId) {
        if self.state.active_player != player {
            self.state.initial_danger = None;
        }
        self.state.active_player = player;
    }

    /// External controllers supply orders after readiness, before automation.
    pub fn set_external_controller(&mut self, actor: PlayerId, external: bool) {
        if external {
            self.state.external_controllers.insert(actor.index());
        } else {
            self.state.external_controllers.remove(actor.index());
        }
    }

    pub fn set_phase(&mut self, phase: Phase) {
        self.state.phase = phase;
    }

    pub fn set_world_era(&mut self, era: Era) {
        if self.state.world_era == era {
            return;
        }
        self.state.world_era = era;
        self.state.refresh_climate();
        for i in 0..self.board().plot_count() {
            let p = PlotId::from_index(i);
            if self.board().natural_wonder(p).is_some() {
                self.state.refresh_plot(p);
            }
        }
        self.state.era_start_turn = self.state.turn;
        self.state.era_transition_turn = None;
    }

    pub fn schedule_era_transition(&mut self, turn: u32) {
        if self.state.era_transition_turn.is_none() {
            self.state.era_transition_turn = Some(turn);
        }
    }

    // --- Players ---

    pub fn add_player(&mut self, mut player: Player) -> PlayerId {
        let id = PlayerId::from_index(self.state.players.slot_count());
        player.id = id;
        player.sync_spy_instances(&player.spy_promotion_counts());
        if player.kind == crate::state::entities::PlayerKind::Major {
            if self.state.start_era() != Era::Ancient {
                player.facts.ages.era_start_shift = 0;
            }
            player.team = c6_core::TeamId::new(id.raw());
            self.state.starting_majors = self.state.starting_majors.saturating_add(1);
        }
        let inserted = self.state.players.insert(player);
        self.state.exploration.push(Default::default());
        debug_assert_eq!(id, inserted);
        self.state.diplomacy.ensure_player(id);

        // Keep tourism vectors sized to player count.
        let n = self.state.players.slot_count();
        for (_, p) in self.state.players.iter_mut() {
            p.cumulative_tourism.resize(n, 0);
        }
        self.refresh_player_effects(id);
        self.runtime.changes.roster_changed = true;
        id
    }

    pub fn set_treasury(&mut self, player: PlayerId, balance: i64, amenity_loss: u16) {
        self.set_treasury_precise(player, balance.saturating_mul(64), amenity_loss);
    }

    pub fn set_treasury_precise(&mut self, player: PlayerId, balance: i64, amenity_loss: u16) {
        self.state.touch_player(player);
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        p.gold = balance.div_euclid(64);
        p.income_fractions.gold = balance.rem_euclid(64) as u8;
        p.bankruptcy_amenities = amenity_loss;
    }

    /// A historic moment (None) and a dedication quest are distinct awards
    /// even when triggered by the same action.
    pub fn award_era_score(
        &mut self,
        player: PlayerId,
        points: u32,
        quest: Option<crate::state::EraQuest>,
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let total = p.facts.ages.era_score.saturating_add(points);
        let points = total - p.facts.ages.era_score;
        if points > 0 {
            p.facts.ages.era_score = total;
            if let Some(source) = quest {
                p.facts.ages.quest_scores.add(source, points);
            }
        }
    }

    pub fn update_player_sight(
        &mut self,
        player: PlayerId,
        mut update: impl FnMut(
            SightEdit<'_>,
            &crate::state::board::Board,
            &c6_core::EntityStore<DistrictId, District>,
        ),
    ) {
        let board = &self.state.board;
        let districts = &self.state.districts;
        let Some(resources) = self.state.resource_visibility(player) else {
            return;
        };
        if let Some(p) = self.state.players.get_mut(player) {
            let previous = self
                .state
                .derived
                .warm()
                .then(|| (p.discovered.clone(), p.visible.clone(), p.detection.clone()));
            let sight = SightEdit {
                kind: p.kind,
                id: p.id,
                resources,
                visible: &mut p.visible,
                surveyed_without_resources: &mut p.surveyed_without_resources,
                discovered: &mut p.discovered,
                detection: &mut p.detection,
                detection_offsets: &mut p.detection_offsets,
                remembered: &mut p.remembered,
            };
            update(sight, board, districts);
            if let Some((mut old, mut visible, mut detection)) = previous {
                let mut changed = Vec::new();
                old.replace_diff(&p.discovered, |i| changed.push(PlotId::from_index(i)));
                let mut sight = Vec::new();
                visible.replace_diff(&p.visible, |i| sight.push(PlotId::from_index(i)));
                detection.replace_diff(&p.detection, |i| sight.push(PlotId::from_index(i)));
                for plot in sight {
                    self.state.touch_plot(plot);
                }
                for plot in changed {
                    self.state.chart_plot(plot);
                }
            }
            self.reconcile_post_reports(player, false);
        }
    }

    pub fn remember_plot(&mut self, player: PlayerId, plot: PlotId, snapshot: RememberedPlot) {
        if let Some(p) = self.state.players.get_mut(player) {
            let discovered = p.discovered.insert(plot.index());
            let old = p.remembered[plot.index()];
            if old.district_city != snapshot.district_city || old.owner() != snapshot.owner() {
                p.trading_post_reports.retain(|&(_, site)| site != plot);
            }
            p.surveyed_without_resources.remove(plot.index());
            p.remembered[plot.index()] = snapshot;
            if discovered {
                self.state.chart_plot(plot);
            }
        }
    }

    // --- Cities & Districts ---

    pub fn insert_city(&mut self, mut city: City) -> CityId {
        let id = CityId::from_index(self.state.cities.slot_count());
        city.id = id;
        if city.faiths.is_empty() {
            city.population_pressure(0);
        }
        let owner = city.owner;
        let plot = city.plot;
        let territory = city.territory.clone();
        let inserted = self.state.cities.insert(city);
        self.state.refresh_cities();
        debug_assert_eq!(id, inserted);
        for p in territory {
            let before = self.state.board.sight_owners(p);
            self.state.board.annex(p, owner);
            self.plot_sight(p, before, self.state.board.sight_owners(p));
            self.state.board.city_owner[p.index()] = id;
            self.plot_changed(p, true);
        }
        if let Some(p) = self.state.players.get_mut(owner) {
            if matches!(
                p.kind,
                crate::state::PlayerKind::Major | crate::state::PlayerKind::CityState
            ) {
                p.start_plot.get_or_insert(plot);
            }
            p.attach_city(id);
            self.state.had_cities.insert(owner.index());
            if p.cities.len() == 1 {
                p.home_continent = Some(self.state.board.continent(plot));
                if p.kind != crate::state::PlayerKind::FreeCities {
                    p.facts.capital = id;
                    if p.original_capital.is_none() {
                        p.original_capital = id;
                    }
                }
            }
        }
        self.refresh_player_effects(owner);
        self.restore_holy_city(plot, id);
        self.register_city_regions(owner, plot);
        self.plot_changed(plot, true);
        id
    }

    #[inline]
    pub fn create_park(&mut self, park: crate::state::works::Park) {
        self.observe_land_use(park.founder, 0, 1);
        self.state.parks.push(park);
        self.state.refresh_city(park.city);
        for plot in park.plots {
            self.plot_changed(plot, true);
        }
    }

    pub fn edit_works(
        &mut self,
        city: CityId,
        edit: impl FnOnce(&mut Vec<crate::state::works::Work>),
    ) {
        let Some(c) = self.state.cities.get_mut(city) else {
            return;
        };
        edit(&mut c.works);
        for work in &c.works {
            if let c6_rules::WorkKind::Product(k, i) = work.kind {
                self.state.created_products[k as usize] |= 1 << i;
            }
            if let Some(relic) = work.relic {
                self.state.created_relics.insert(relic as usize);
            }
        }
        self.state.refresh_city(city);
    }

    pub fn edit_city(&mut self, id: CityId, f: impl FnOnce(&mut City)) {
        // Balance, queue and health edits don't change the city's effect
        // sources or construction sites. Compare the inputs to those stores.
        let sources = |c: &City| {
            (
                (
                    c.population,
                    c.majority_religion(),
                    c.buildings,
                    c.pillaged_buildings,
                    c.building_legacies,
                    c.engineers,
                    c.medici_bank,
                    c.occupied,
                ),
                (
                    c.territory.clone(),
                    c.districts.clone(),
                    c.wonder_districts.clone(),
                    c.works.clone(),
                    c.zoning.clone(),
                    c.building_plots.clone(),
                    c.pending_renewables.clone(),
                    c.building_eras.clone(),
                ),
                (
                    c.erased_building_cards,
                    c.erased_building_percent.clone(),
                    c.erased_consulate_faith,
                    c.power_demand,
                    c.power_supplied,
                    c.incoming_trade_bonuses,
                    c.loyalty,
                ),
            )
        };
        if let Some(c) = self.state.cities.get_mut(id) {
            let before = sources(c);
            let workers = c.worked_plots.clone();
            let owner = c.owner;
            let plot = c.plot;
            let previous = c.population;
            let buildings = (c.buildings, c.pillaged_buildings);
            let posts = c.trading_posts;
            f(c);
            if !c.construction_requests.is_empty() {
                c.construction_requests
                    .retain(|req| c.queue.iter().any(|o| req.matches(o.item)));
            }
            if c.population != previous {
                c.population_pressure(previous);
            }
            debug_assert_eq!(
                owner, c.owner,
                "use WorldMut::transfer_city to change owner"
            );
            debug_assert_eq!(plot, c.plot, "a city cannot move");
            let changed = buildings != (c.buildings, c.pillaged_buildings);
            let trade = posts != c.trading_posts;
            if before != sources(c) {
                self.state.refresh_city(id);
            } else if workers != c.worked_plots {
                self.state.refresh_workers(id);
            } else {
                self.state.touch_city(id);
            }
            if changed {
                self.refresh_player_effects(owner);
            }
            if trade {
                self.state.refresh_posts();
                self.state.refresh_trade(owner);
            }
        }
    }

    pub fn claim_plot_for_city(&mut self, city_id: CityId, plot: PlotId) {
        let Some(city) = self.state.cities.get_mut(city_id) else {
            return;
        };
        let owner = city.owner;
        let before = self.state.board.sight_owners(plot);
        self.state.board.annex(plot, owner);

        self.state.board.city_owner[plot.index()] = city_id;
        if !city.territory.contains(&plot) {
            city.next_culture_plot = None;
            if city.plot != plot {
                city.plots_acquired = city.plots_acquired.saturating_add(1);
            }
            city.territory.push(plot);
        }
        self.state.refresh_city(city_id);
        self.plot_sight(plot, before, self.state.board.sight_owners(plot));
        self.plot_changed(plot, true);
    }

    pub fn set_pending_capture(&mut self, pending: Option<crate::state::PendingCapture>) {
        self.state.pending_capture = pending;
    }

    fn detach_city(&mut self, city_id: CityId, owner: PlayerId, transfer: bool) {
        self.discard_city_sites(city_id);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.detach_city(city_id);
            p.luxury_allocations.retain(|&(id, _)| id != city_id);
            if p.facts.capital == city_id {
                // City::Manager::Transfer relocates the palace. Direct destruction
                // (including non-major conquests) does not select a new capital.
                p.facts.capital = CityId::NONE;
                if transfer {
                    // FindandMovetoNewCapital keeps the first city in a population tie.
                    let mut highest = 0;
                    let mut capital = CityId::NONE;
                    for id in p.cities_in_slot_order() {
                        if let Some(c) = self.state.cities.get(id)
                            && !c.occupied
                            && c.population > highest
                        {
                            capital = id;
                            highest = c.population;
                        }
                    }
                    p.facts.capital = capital;
                }
            }
            p.unassign_governor(city_id);
            p.facts
                .governors
                .sites
                .retain(|&(_, city, _)| city != city_id);
        }
        // A captured or razed city also loses every visiting ambassador.
        for (id, p) in self.state.players.iter_mut() {
            if id == owner {
                continue;
            }
            let assigned =
                p.facts.governor_assignments[c6_rules::GovernorKind::Amani as usize] == city_id;
            p.facts
                .governors
                .sites
                .retain(|&(_, site, _)| site != city_id);
            if assigned {
                p.unassign_governor(city_id);
                self.state.waypoints.clear();
                self.runtime
                    .changes
                    .diplomacy_changed(&mut self.state.derived, id, owner);
            }
        }
        self.expel_city_spies(city_id);
        self.cancel_city_trade(city_id);
        self.refresh_player_effects(owner);
    }

    pub fn transfer_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.reassign_city(city_id, new_owner);
        self.revive(new_owner);
    }

    /// During liberation the city is created before OnCityLiberated
    /// restores the recipient and registers its victory requirements.
    pub fn reassign_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.assign_territory(city_id, new_owner, false);
    }

    /// The recipient's outer plots enter sight only as restore_inherited_plots
    /// annexes the first ring and then restores earlier purchases.
    pub fn begin_city_replacement(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.assign_territory(city_id, new_owner, true);
    }

    fn assign_territory(&mut self, city_id: CityId, new_owner: PlayerId, rebuilding: bool) {
        let (old_owner, plot, territory) = {
            let city = self.state.cities.get_mut(city_id).expect("live city");
            let old = city.owner;
            if old != new_owner {
                city.inherit_religion(self.state.players.get(old).unwrap());
                // Transfer destroys the old trade component. The new
                // owner may receive a post via acquisition effects.
                city.ownership_generation += 1;
                city.pending_renewables.clear();
                city.building_legacies = Default::default();
                city.erased_building_cards = Default::default();
                city.erased_building_percent.clear();
                city.erased_consulate_faith = 0;
                city.trading_posts = Default::default();
                // Transfer replays SetPillaged with fromCityTransfer, restoring repair credit.
                city.full_cost_repairs = Default::default();
                city.repair_plots.clear();
                city.barrier_repair_credit = None;
                city.foreign_routes_passing_through = 0;
                city.owner_before_occupation = None;
                city.identity.liberator = None;
                city.identity.fraction_q8 = 0;
                city.identity.last_change_q8 = 0;
                city.identity.trend = Default::default();
                city.identity.rebelled_from = None;
                city.identity.gifted_from = None;
                city.occupied = false;
                city.occupation_grievances.clear();
            }
            city.owner = new_owner;
            (old, city.plot, city.territory.clone())
        };
        if old_owner == new_owner {
            return;
        }
        self.state
            .diplomacy
            .city_reports
            .retain(|r| r.city != city_id);
        for damage in &mut self.state.board.damaged_wonders {
            if self.state.wonders_built[damage.kind.index()] == WonderStatus::Standing(city_id) {
                damage.credited = true;
            }
        }
        self.state.board.canal_centers.retain(|&p| p != plot);
        // DestroyAll releases the last district first. Restoration creates
        // the center first and takes the most recently vacated local slot.
        let city = self.state.cities.get(city_id).unwrap();
        self.state
            .players
            .get_mut(old_owner)
            .unwrap()
            .detach_city_sites(city);
        self.state
            .players
            .get_mut(new_owner)
            .unwrap()
            .attach_city_sites(city);
        self.transfer_reactor(city_id);
        self.cancel_tribe_targets(city_id);
        self.cancel_retaliation_targets(city_id);
        self.destroy_city_air_bases(city_id);
        self.end_assignments(city_id, None);
        for p in territory {
            let b = &mut self.state.board;
            let before = b.sight_owners(p);
            b.owner[p.index()] = new_owner;
            // City transfers preserve the previous owner's pillage flags.
            if b.improvement_owner(p) == Some(old_owner) {
                b.assign_improvement(p, new_owner);
            } else if b.improvement(p).is_some() {
                b.clear_improvement(p);
            }
            let after = if rebuilding && p != plot {
                [PlayerId::NONE; 2]
            } else {
                b.sight_owners(p)
            };
            self.plot_sight(p, before, after);
            self.plot_changed(p, true);
        }
        self.detach_city(city_id, old_owner, true);
        self.check_occupation_claim(old_owner, new_owner);
        self.register_city_regions(new_owner, plot);
        if let Some(new_p) = self.state.players.get_mut(new_owner) {
            new_p.attach_city(city_id);
            self.state.had_cities.insert(new_owner.index());
            if new_p.cities.len() == 1 {
                new_p.home_continent = Some(self.state.board.continent(plot));
                if new_p.kind != crate::state::PlayerKind::FreeCities {
                    new_p.facts.capital = city_id;
                }
            }
        }
        self.state.refresh_cities();
        self.plot_changed(plot, true);
    }

    fn destroy_city_air_bases(&mut self, city_id: CityId) {
        if self.state.flights.is_empty() {
            return;
        }
        self.destroy_base(Base::Center(city_id));
        if let Some(city) = self.state.cities.get(city_id) {
            for district in city.districts.clone() {
                self.destroy_base(Base::Aerodrome(district));
            }
        }
    }

    pub fn remove_city(&mut self, city_id: CityId) -> Option<City> {
        self.cancel_tribe_targets(city_id);
        self.cancel_retaliation_targets(city_id);
        self.destroy_city_air_bases(city_id);
        self.end_assignments(city_id, None);
        let city = self.state.cities.remove(city_id)?;
        self.state
            .diplomacy
            .city_reports
            .retain(|r| r.city != city_id);
        self.state.board.canal_centers.retain(|&p| p != city.plot);
        self.remove_reactors(|r| r.city == city_id);
        self.state.parks.retain(|p| p.city != city_id);
        for &p in &city.territory {
            if self.state.board.city_owner[p.index()] == city_id {
                self.plot_sight(p, self.state.board.sight_owners(p), [PlayerId::NONE; 2]);
                self.state.board.owner[p.index()] = PlayerId::NONE;
                self.state.board.clear_improvement(p);
                self.state.board.villages.remove(p.index());

                self.state.board.city_owner[p.index()] = CityId::NONE;
                let wonder = self.state.board.wonder[p.index()];
                if wonder.is_some() {
                    self.state.board.clear_wonder_damage(wonder);
                    self.state.wonders_built[wonder.index()] = WonderStatus::Destroyed;
                    self.state.board.wonder[p.index()] = WonderKind::NONE;
                }
                self.plot_changed(p, true);
            }
        }
        let owner = self.state.players.get_mut(city.owner).unwrap();
        owner.detach_city_sites(&city);
        for &did in &city.districts {
            self.remove_district(did);
        }
        self.detach_city(city_id, city.owner, false);
        self.clear_holy_city(city_id);
        // The previous majority belongs to the destroyed city. A new
        // settlement inherits the holy coordinates alone.
        if self
            .state
            .congress
            .last_holy_majorities
            .iter()
            .any(|e| e.0 == city.plot)
        {
            self.edit_congress(|congress| {
                congress.last_holy_majorities.retain(|e| e.0 != city.plot)
            });
        }
        self.plot_changed(city.plot, true);
        self.state.refresh_cities();
        Some(city)
    }

    // --- Board mutations ---

    pub fn set_fallout(&mut self, plot: PlotId, duration: u32) {
        self.state.fallout.retain(|(p, _)| *p != plot);
        if duration > 0 {
            self.state.fallout.push((plot, self.state.turn + duration));
        }
        self.plot_changed(plot, true);
    }

    pub fn fire_silo(&mut self, plot: PlotId) {
        self.state.fired_silos.push(plot);
        self.plot_changed(plot, true);
    }

    pub fn edit_arsenal(
        &mut self,
        player: PlayerId,
        update: impl FnOnce(&mut crate::state::Arsenal),
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        update(&mut p.arsenal);
    }

    pub fn set_route(&mut self, plot: PlotId, tier: RouteTier) {
        self.state.board.route[plot.index()] = tier;
        self.state.board.route_pillaged.remove(plot.index());
        // Standard 44, 296484. A trader laying a distant road does
        // not cancel the scout's wait for tomorrow's rainforest step.
        self.state.waypoints.retain(|(unit, steps)| {
            if self.state.units.get(*unit).is_some_and(|u| u.plot == plot)
                || steps.iter().any(|p| p.plot == plot)
            {
                return false;
            }
            true
        });
        self.plot_changed(plot, false);
    }

    pub fn set_river(&mut self, a: PlotId, dir: Direction) {
        let neighbor = self.state.board.geometry.neighbor(a, dir);
        // XP2 stores the east, southeast and southwest edges locally.
        // These can reach the clipped grid rim with no second bank.
        if neighbor.is_none()
            && !matches!(
                dir,
                Direction::East | Direction::SouthEast | Direction::SouthWest
            )
        {
            return;
        }
        self.state.board.river_mask[a.index()] |= dir.bit();
        self.state.board.refresh_fresh_water(a);
        self.plot_changed(a, true);
        if let Some(b) = neighbor {
            self.state.board.river_mask[b.index()] |= dir.opposite().bit();
            self.state.board.refresh_fresh_water(b);
            self.plot_changed(b, true);
        }
    }

    pub fn set_cliff(&mut self, a: PlotId, dir: Direction) {
        if let Some(b) = self.state.board.geometry.neighbor(a, dir) {
            self.state.board.cliff_mask[a.index()] |= dir.bit();
            self.state.board.cliff_mask[b.index()] |= dir.opposite().bit();
            self.plot_changed(b, true);
            self.plot_changed(a, true);
        }
    }

    pub fn set_continent(&mut self, plot: PlotId, continent: u8) {
        self.state.board.continent[plot.index()] = continent;
        self.plot_changed(plot, true);
    }

    pub fn recompute_fresh_water(&mut self) {
        self.state.board.recompute_fresh_water();
    }

    // --- Religion & Great People ---

    pub fn remember_moment(&mut self, player: PlayerId, key: crate::state::MomentKey) -> bool {
        if self.state.history.contains(&(player, key)) {
            return false;
        }
        self.state.history.push((player, key));
        true
    }

    pub fn insert_religion(&mut self, religion: Religion) -> ReligionId {
        let holy = religion.holy_city;
        let id = self.register_religion(religion);
        self.edit_city(holy, |c| c.found_religion(id));
        id
    }

    /// Register before the simulation processes the conversions at each holy site.
    pub fn register_religion(&mut self, religion: Religion) -> ReligionId {
        let identity = self
            .state
            .default_religion()
            .expect("no available named religion");
        self.register_religion_with_identity(religion, identity)
    }

    pub fn register_religion_with_identity(
        &mut self,
        mut religion: Religion,
        identity: c6_rules::ReligionIdentity,
    ) -> ReligionId {
        assert!(
            self.state
                .available_religions()
                .any(|kind| kind == identity.kind())
        );
        self.state.religion_identities.push(identity);
        let id = ReligionId::from_index(self.state.religions.slot_count());
        religion.id = id;
        let founder = religion.founder;
        let holy = religion.holy_city;
        let mut order = [None; 4];
        religion.update_order(&mut order);
        self.state.religions.insert(religion);
        if let Some(p) = self.state.players.get_mut(founder) {
            p.facts.religion = Some(id);
            p.religion_progress.belief_order = order;
            p.religion_progress.founded_turn = Some(self.state.turn);
            p.religion_progress.holy_plot = self.state.cities.get(holy).map(|c| c.plot);
        }
        self.refresh_player_effects(founder);
        if let Some(city) = self.state.cities.get(holy) {
            self.remember_moment(
                founder,
                crate::state::MomentKey::ReligionFounded(id, city.plot),
            );
        }
        id
    }

    pub fn edit_religion(&mut self, id: ReligionId, change: impl FnOnce(&mut Religion)) {
        if let Some(religion) = self.state.religions.get_mut(id) {
            change(religion);
            if let Some(p) = self.state.players.get_mut(religion.founder) {
                religion.update_order(&mut p.religion_progress.belief_order);
            }
        }
        self.state.refresh_bonuses();
    }

    // --- Diplomacy ---

    pub fn quests_mut(&mut self) -> &mut crate::state::quests::Quests {
        &mut self.state.quests
    }

    pub fn intelligence_mut(&mut self) -> &mut crate::state::intelligence::Intelligence {
        &mut self.state.intelligence
    }

    pub fn edit_congress<R>(
        &mut self,
        edit: impl FnOnce(&mut crate::state::congress::Congress) -> R,
    ) -> R {
        let result = edit(&mut self.state.congress);
        self.runtime.changes.supply_changed = true;
        self.state.refresh_bonuses();
        result
    }

    pub fn set_emergency_access(&mut self, a: PlayerId, b: PlayerId, open: bool) {
        let old = self.state.diplomacy.get(a, b);
        self.state.diplomacy.emergency_access(a, b, open);
        self.alliance_sight(a, b, old);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
    }
    pub fn set_alliance_points(&mut self, a: PlayerId, b: PlayerId, points: i32) {
        let old = self.state.diplomacy.get(a, b);
        self.state.diplomacy.set_alliance_points(a, b, points);
        self.alliance_sight(a, b, old);
        // Ordinary progress cannot change the shared sight graph.
        if old.alliance_level(self.state.game_speed())
            != self
                .state
                .diplomacy
                .get(a, b)
                .alliance_level(self.state.game_speed())
        {
            self.state.waypoints.clear();
            self.runtime
                .changes
                .diplomacy_changed(&mut self.state.derived, a, b);
            self.state.refresh_bonuses();
        }
    }

    pub fn add_deal(&mut self, deal: crate::state::diplomacy::Deal) {
        let (a, b) = (deal.from, deal.to);
        let active = deal.active;
        let alliance = deal.terms.alliance.is_some();
        if active && (deal.terms.friendship || alliance) {
            self.declaration(a, b, deal.terms.friendship, alliance);
        }
        self.state.diplomacy.deals.push(deal);
        if active {
            let old = self.state.diplomacy.get(a, b);
            self.state.diplomacy.refresh_agreements(a, b);
            self.alliance_sight(a, b, old);
            if alliance {
                // Agreements::Enact calls SetHasAllied on the recipient.
                self.pact_signal(b, a, true);
                self.expel_allied_spies(a, b);
            }
        }
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.state.refresh_bonuses();
    }

    /// Publish one additional item on an already enacted payment schedule.
    pub fn edit_deal_payment(
        &mut self,
        index: usize,
        payer: PlayerId,
        edit: impl FnOnce(&mut crate::state::diplomacy::Payment),
    ) {
        self.append_deal_item(index, payer, None, edit);
    }

    pub fn append_deal_item(
        &mut self,
        index: usize,
        payer: PlayerId,
        kind: Option<crate::state::diplomacy::Exchange>,
        edit: impl FnOnce(&mut crate::state::diplomacy::Payment),
    ) {
        let d = &mut self.state.diplomacy.deals[index];
        d.terms.exchange_order.extend(kind);
        let (a, b) = (d.from, d.to);
        assert!(d.active && (payer == a || payer == b));
        edit(if payer == a {
            &mut d.terms.give
        } else {
            &mut d.terms.request
        });
        self.state.diplomacy.refresh_agreements(a, b);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.state.refresh_bonuses();
    }

    pub fn remove_deal(&mut self, index: usize) -> crate::state::diplomacy::Deal {
        let deal = self.state.diplomacy.deals.remove(index);
        let (a, b) = (deal.from, deal.to);
        if deal.active {
            let old = self.state.diplomacy.get(a, b);
            self.state.diplomacy.refresh_agreements(a, b);
            self.alliance_sight(a, b, old);
            // IndividualSetHasAllied displaces on expiry too. An agent
            // already traveling at ratification can have arrived since.
            if deal.terms.alliance.is_some() && !self.state.diplomacy.get(a, b).alliance {
                // DiplomaticRelations expires alliances in seat order.
                self.pact_signal(a.min(b), a.max(b), false);
                self.expel_allied_spies(a, b);
            }
        }
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.state.refresh_bonuses();
        deal
    }

    pub fn set_met(&mut self, a: PlayerId, b: PlayerId) {
        if !self.state.diplomacy.has_met(a, b) {
            self.state.diplomacy.set_met(a, b, self.state.turn);
            for (major, minor) in [(a, b), (b, a)] {
                self.age_opinion(major, minor);
                if self
                    .state
                    .players
                    .get(minor)
                    .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
                    && self.state.players.get(major).is_some_and(|p| {
                        p.kind == crate::state::PlayerKind::Major
                            && p.envoys_available > 0
                            && p.envoys_considered
                    })
                {
                    self.edit_player(major, |player| player.envoys_considered = false);
                }
            }
            self.state.waypoints.clear();
            self.runtime
                .changes
                .diplomacy_changed(&mut self.state.derived, a, b);
            self.state.refresh_bonuses();
        }
    }

    pub fn set_open_borders(&mut self, host: PlayerId, visitor: PlayerId, open: bool) {
        self.state.diplomacy.set_open_borders(host, visitor, open);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, host, visitor);
    }

    pub fn add_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        let old = self.state.suzerain(city_state);
        self.credit_envoys(sender, city_state, delta);
        self.update_patron_sight(city_state, old);
    }
    fn update_patron_sight(&mut self, minor: PlayerId, old: Option<PlayerId>) {
        let new = self.state.suzerain(minor);
        if old != new {
            if let Some(p) = old {
                self.refresh_player_effects(p);
                self.change_shared_sight(minor, p, false);
            }
            if let Some(p) = new {
                self.refresh_player_effects(p);
                self.change_shared_sight(minor, p, true);
            }
        }
    }
    /// For influence resolution, which aligns wars and returns a levy
    /// between the outgoing and incoming sight changes.
    pub fn credit_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        self.state.diplomacy.add_envoys(sender, city_state, delta);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, sender, city_state);
        self.state.refresh_bonuses();
    }

    pub fn remove_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        let old = self.state.suzerain(city_state);
        self.debit_envoys(sender, city_state, n);
        self.update_patron_sight(city_state, old);
    }
    pub fn debit_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        self.state.diplomacy.remove_envoys(sender, city_state, n);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, sender, city_state);
        self.state.refresh_bonuses();
    }

    /// OnNuclearWeaponDetonated precedes any new declarations caused by the blast.
    pub fn record_detonation(&mut self, aggressor: PlayerId) {
        for (opponent, _) in self.state.players.iter() {
            if self.state.is_at_war(opponent, aggressor) {
                self.state.diplomacy.record_detonation(opponent, aggressor);
            }
        }
    }

    pub fn change_weariness(&mut self, a: PlayerId, b: PlayerId, amount: i32) {
        self.state.diplomacy.change_weariness(a, b, amount);
    }

    pub fn add_grievances(&mut self, against: PlayerId, victim: PlayerId, amount: i32) {
        let amount = if amount > 0 {
            self.adjusted_grievances(against, victim, amount)
        } else {
            amount
        };
        self.change_grievance_balance(against, victim, amount);
    }

    pub(in crate::state) fn change_grievance_balance(
        &mut self,
        against: PlayerId,
        victim: PlayerId,
        amount: i32,
    ) {
        self.state.diplomacy.add_grievances(against, victim, amount);
    }
}

impl Changes {
    fn diplomacy_changed(&mut self, derived: &mut super::derived::Cache, a: PlayerId, b: PlayerId) {
        derived.relations(a, b);
        self.supply_changed = true;

        for id in [a, b] {
            if id.is_some() {
                self.diplomacy.insert(id.index());
            }
        }
    }
}

impl WorldMut<'_> {
    fn refresh_player_effects(&mut self, id: PlayerId) {
        self.state.refresh_player(id);
        if let Some(map) = self.runtime.map.get_mut()
            && let Some(player) = self.state.players().get(id)
        {
            for &unit in &player.units {
                if let Some(u) = self.state.units().get(unit) {
                    crate::movement::navigation::LiveMap::include_unit(
                        map, self.rules, self.state, u,
                    );
                }
            }
        }
    }
    fn include_movement_class(&mut self, id: UnitId) {
        if let Some(map) = self.runtime.map.get_mut()
            && let Some(u) = self.state.units().get(id)
        {
            crate::movement::navigation::LiveMap::include_unit(map, self.rules, self.state, u);
        }
    }
    fn unit_placed(&mut self, id: UnitId, from: Option<PlotId>, to: PlotId, scout: bool) {
        let rt = &mut *self.runtime;
        if let Some(p) = from {
            self.state.unlink_unit(id, p);
        }
        self.state.link_unit(id, to);
        if !rt.is_live() {
            return;
        }

        self.include_movement_class(id);
        let u = *self.unit(id);
        crate::engine::arrivals::arrive(self, Some((id, u.owner)), from, to);
        visibility::units::unit(self, u, from.is_some_and(|p| p.is_some()), true, scout);
    }
    fn unit_removed(&mut self, u: crate::state::Unit) {
        let rt = &mut *self.runtime;
        if u.plot.is_none() {
            return;
        }

        if !rt.is_live() {
            return;
        }
        crate::movement::zoc::release_after_removal(self, u.kind, u.plot);
        visibility::units::unit(self, u, true, false, false);
    }
    fn apply_alliance_sight(
        &mut self,
        donor: PlayerId,
        viewer: PlayerId,
        before: AllianceSight,
        after: AllianceSight,
        blocker: bool,
    ) {
        if !self.runtime.is_live() {
            return;
        }
        let r = self.rules;
        let enabled = || visibility::alliance_trait(r, self.state(), donor, viewer);
        let added = after.resolve(enabled);
        if added != before.resolve(enabled) {
            visibility::units::share(self, donor, viewer, added, blocker);
        }
    }
    fn refresh_sight(&mut self, owner: PlayerId) {
        if self.runtime.is_live() {
            let r = self.rules;
            let mask = visibility::recipients(r, self.state(), BitMask64::bit(owner.index()));
            visibility::refresh_changed(self, mask, BitMask64::EMPTY);
        }
    }
}
