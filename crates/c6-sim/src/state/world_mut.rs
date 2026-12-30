use super::derived::Change;
use crate::state::reports::AllianceSight;
use crate::{SimRuntime, visibility};
use c6_core::BitMask64;
use std::sync::Arc;

mod air;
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
    depth: usize,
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
            depth: 0,
            patron_transitions: Vec::new(),
        }
    }
    fn operation<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        if self.depth == 0 {
            self.settle();
        }
        result
    }

    /// Make earlier writes visible to a read inside a compound operation.
    pub fn settle(&mut self) {
        self.state.settle();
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
        self.operation(|this| {
            for &p in plots {
                this.state.changed(Change::Tile(p));
            }
        })
    }

    fn plot_changed(&mut self, plot: PlotId, routes: bool) {
        self.state.changed(Change::Tile(plot));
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
        self.operation(|this| {
            if this.state.turn != turn {
                this.state.revived_this_turn = c6_core::BitMask64::EMPTY;
                this.state.fired_silos.clear();
                let mut expired = Vec::new();
                this.state.fallout.retain(|&(plot, until)| {
                    if until <= turn {
                        expired.push(plot);
                    }
                    until > turn
                });
                for plot in expired {
                    this.plot_changed(plot, true);
                }
            }
            this.state.turn = turn;
        })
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
        self.operation(|this| {
            if this.state.world_era == era {
                return;
            }
            this.state.world_era = era;
            this.state.changed(Change::Climate);
            for i in 0..this.board().plot_count() {
                let p = PlotId::from_index(i);
                if this.board().natural_wonder(p).is_some() {
                    this.state.changed(Change::Tile(p));
                }
            }
            this.state.era_start_turn = this.state.turn;
            this.state.era_transition_turn = None;
        })
    }

    pub fn schedule_era_transition(&mut self, turn: u32) {
        if self.state.era_transition_turn.is_none() {
            self.state.era_transition_turn = Some(turn);
        }
    }

    // --- Players ---

    pub fn add_player(&mut self, mut player: Player) -> PlayerId {
        self.operation(|this| {
            let id = PlayerId::from_index(this.state.players.slot_count());
            player.id = id;
            player.sync_spy_instances(&player.spy_promotion_counts());
            if player.kind == crate::state::entities::PlayerKind::Major {
                if this.state.start_era() != Era::Ancient {
                    player.facts.ages.era_start_shift = 0;
                }
                player.team = c6_core::TeamId::new(id.raw());
                this.state.starting_majors = this.state.starting_majors.saturating_add(1);
            }
            let inserted = this.state.players.insert(player);
            this.state.changed(Change::Player(id));
            this.state.exploration.push(Default::default());
            debug_assert_eq!(id, inserted);
            this.state.diplomacy.ensure_player(id);

            // Keep tourism vectors sized to player count.
            let n = this.state.players.slot_count();
            for (_, p) in this.state.players.iter_mut() {
                p.cumulative_tourism.resize(n, 0);
            }
            this.runtime.changes.roster_changed = true;
            id
        })
    }

    pub fn set_treasury(&mut self, player: PlayerId, balance: i64, amenity_loss: u16) {
        self.set_treasury_precise(player, balance.saturating_mul(64), amenity_loss);
    }

    pub fn set_treasury_precise(&mut self, player: PlayerId, balance: i64, amenity_loss: u16) {
        self.operation(|this| {
            this.state.changed(Change::Account(player));
            let Some(p) = this.state.players.get_mut(player) else {
                return;
            };
            p.gold = balance.div_euclid(64);
            p.income_fractions.gold = balance.rem_euclid(64) as u8;
            p.bankruptcy_amenities = amenity_loss;
        })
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
        self.operation(|this| {
            let board = &this.state.board;
            let districts = &this.state.districts;
            let Some(resources) = this.state.resource_visibility(player) else {
                return;
            };
            if let Some(p) = this.state.players.get_mut(player) {
                let previous = this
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
                        this.state.changed(Change::UnitStats(plot));
                    }
                    for plot in changed {
                        this.state.changed(Change::Chart(plot));
                    }
                }
                this.reconcile_post_reports(player, false);
            }
        })
    }

    pub fn remember_plot(&mut self, player: PlayerId, plot: PlotId, snapshot: RememberedPlot) {
        self.operation(|this| {
            if let Some(p) = this.state.players.get_mut(player) {
                let discovered = p.discovered.insert(plot.index());
                let old = p.remembered[plot.index()];
                if old.district_city != snapshot.district_city || old.owner() != snapshot.owner() {
                    p.trading_post_reports.retain(|&(_, site)| site != plot);
                }
                p.surveyed_without_resources.remove(plot.index());
                p.remembered[plot.index()] = snapshot;
                if discovered {
                    this.state.changed(Change::Chart(plot));
                }
            }
        })
    }

    // --- Cities & Districts ---

    pub fn insert_city(&mut self, mut city: City) -> CityId {
        self.operation(|this| {
            let id = CityId::from_index(this.state.cities.slot_count());
            city.id = id;
            if city.faiths.is_empty() {
                city.population_pressure(0);
            }
            let owner = city.owner;
            let plot = city.plot;
            let territory = city.territory.clone();
            let inserted = this.state.cities.insert(city);
            this.state.changed(Change::City(id));
            this.state.changed(Change::Cities);
            this.state.changed(Change::Player(owner));
            debug_assert_eq!(id, inserted);
            for p in territory {
                let before = this.state.board.sight_owners(p);
                this.state.board.annex(p, owner);
                this.plot_sight(p, before, this.state.board.sight_owners(p));
                this.state.board.city_owner[p.index()] = id;
                this.plot_changed(p, true);
            }
            if let Some(p) = this.state.players.get_mut(owner) {
                if matches!(
                    p.kind,
                    crate::state::PlayerKind::Major | crate::state::PlayerKind::CityState
                ) {
                    p.start_plot.get_or_insert(plot);
                }
                p.attach_city(id);
                this.state.had_cities.insert(owner.index());
                if p.cities.len() == 1 {
                    p.home_continent = Some(this.state.board.continent(plot));
                    if p.kind != crate::state::PlayerKind::FreeCities {
                        p.facts.capital = id;
                        if p.original_capital.is_none() {
                            p.original_capital = id;
                        }
                    }
                }
            }
            this.restore_holy_city(plot, id);
            this.register_city_regions(owner, plot);
            this.plot_changed(plot, true);
            id
        })
    }

    #[inline]
    pub fn create_park(&mut self, park: crate::state::works::Park) {
        self.operation(|this| {
            this.observe_land_use(park.founder, 0, 1);
            this.state.parks.push(park);
            for plot in park.plots {
                this.plot_changed(plot, true);
            }
        })
    }

    pub fn edit_works(
        &mut self,
        city: CityId,
        edit: impl FnOnce(&mut Vec<crate::state::works::Work>),
    ) {
        self.operation(|this| {
            this.state.changed(Change::City(city));
            let Some(c) = this.state.cities.get_mut(city) else {
                return;
            };
            edit(&mut c.works);
            for work in &c.works {
                if let c6_rules::WorkKind::Product(k, i) = work.kind {
                    this.state.created_products[k as usize] |= 1 << i;
                }
                if let Some(relic) = work.relic {
                    this.state.created_relics.insert(relic as usize);
                }
            }
        })
    }

    pub fn edit_city(&mut self, id: CityId, f: impl FnOnce(&mut City)) {
        self.operation(|this| {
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
            if let Some(c) = this.state.cities.get_mut(id) {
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
                let change = if before != sources(c) {
                    Change::City(id)
                } else if workers != c.worked_plots {
                    Change::Workers(id)
                } else {
                    Change::CityStatus(id)
                };
                this.state.changed(change);
                if changed {
                    this.state.changed(Change::Player(owner));
                }
                if trade {
                    this.state.changed(Change::Posts);
                    this.state.changed(Change::Trade(owner));
                }
            }
        })
    }

    pub fn claim_plot_for_city(&mut self, city_id: CityId, plot: PlotId) {
        self.operation(|this| {
            this.state.changed(Change::City(city_id));
            let Some(city) = this.state.cities.get_mut(city_id) else {
                return;
            };
            let owner = city.owner;
            let before = this.state.board.sight_owners(plot);
            this.state.board.annex(plot, owner);

            this.state.board.city_owner[plot.index()] = city_id;
            if !city.territory.contains(&plot) {
                city.next_culture_plot = None;
                if city.plot != plot {
                    city.plots_acquired = city.plots_acquired.saturating_add(1);
                }
                city.territory.push(plot);
            }
            this.plot_sight(plot, before, this.state.board.sight_owners(plot));
            this.plot_changed(plot, true);
        })
    }

    pub fn set_pending_capture(&mut self, pending: Option<crate::state::PendingCapture>) {
        self.state.pending_capture = pending;
    }

    fn detach_city(&mut self, city_id: CityId, owner: PlayerId, transfer: bool) {
        self.operation(|this| {
            this.state.changed(Change::City(city_id));
            this.state.changed(Change::Cities);
            this.state.changed(Change::Player(owner));
            this.discard_city_sites(city_id);
            if let Some(p) = this.state.players.get_mut(owner) {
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
                            if let Some(c) = this.state.cities.get(id)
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
            for (id, p) in this.state.players.iter_mut() {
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
                    this.state.waypoints.clear();
                    this.runtime
                        .changes
                        .diplomacy_changed(&mut this.state.derived, id, owner);
                }
            }
            this.expel_city_spies(city_id);
            this.cancel_city_trade(city_id);
        })
    }

    pub fn transfer_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.operation(|this| {
            this.reassign_city(city_id, new_owner);
            this.revive(new_owner);
        })
    }

    /// During liberation the city is created before OnCityLiberated
    /// restores the recipient and registers its victory requirements.
    pub fn reassign_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.assign_territory(city_id, new_owner, false);
    }

    /// The recipient's outer plots enter sight only as rebuild_territory
    /// annexes the first ring and then restores earlier purchases.
    pub fn begin_city_replacement(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.assign_territory(city_id, new_owner, true);
    }

    fn assign_territory(&mut self, city_id: CityId, new_owner: PlayerId, rebuilding: bool) {
        self.operation(|this| {
            this.state.changed(Change::Player(new_owner));
            this.state.changed(Change::City(city_id));
            let (old_owner, plot, territory) = {
                let city = this.state.cities.get_mut(city_id).expect("live city");
                let old = city.owner;
                if old != new_owner {
                    city.inherit_religion(this.state.players.get(old).unwrap());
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
            this.state
                .diplomacy
                .city_reports
                .retain(|r| r.city != city_id);
            for damage in &mut this.state.board.damaged_wonders {
                if this.state.wonders_built[damage.kind.index()] == WonderStatus::Standing(city_id)
                {
                    damage.credited = true;
                }
            }
            this.state.board.canal_centers.retain(|&p| p != plot);
            // DestroyAll releases the last district first. Restoration creates
            // the center first and takes the most recently vacated local slot.
            let city = this.state.cities.get(city_id).unwrap();
            this.state
                .players
                .get_mut(old_owner)
                .unwrap()
                .detach_city_sites(city);
            this.state
                .players
                .get_mut(new_owner)
                .unwrap()
                .attach_city_sites(city);
            this.transfer_reactor(city_id);
            this.cancel_tribe_targets(city_id);
            this.cancel_retaliation_targets(city_id);
            this.destroy_city_air_bases(city_id);
            this.end_assignments(city_id, None);
            for p in territory {
                let b = &mut this.state.board;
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
                this.plot_sight(p, before, after);
                this.plot_changed(p, true);
            }
            this.detach_city(city_id, old_owner, true);
            this.check_occupation_claim(old_owner, new_owner);
            this.register_city_regions(new_owner, plot);
            if let Some(new_p) = this.state.players.get_mut(new_owner) {
                new_p.attach_city(city_id);
                this.state.had_cities.insert(new_owner.index());
                if new_p.cities.len() == 1 {
                    new_p.home_continent = Some(this.state.board.continent(plot));
                    if new_p.kind != crate::state::PlayerKind::FreeCities {
                        new_p.facts.capital = city_id;
                    }
                }
            }
            this.plot_changed(plot, true);
        })
    }

    fn destroy_city_air_bases(&mut self, city_id: CityId) {
        self.operation(|this| {
            if this.state.flights.is_empty() {
                return;
            }
            this.destroy_base(Base::Center(city_id));
            if let Some(city) = this.state.cities.get(city_id) {
                for district in city.districts.clone() {
                    this.destroy_base(Base::Aerodrome(district));
                }
            }
        })
    }

    pub fn remove_city(&mut self, city_id: CityId) -> Option<City> {
        self.operation(|this| {
            this.cancel_tribe_targets(city_id);
            this.cancel_retaliation_targets(city_id);
            this.destroy_city_air_bases(city_id);
            this.end_assignments(city_id, None);
            let city = this.state.cities.remove(city_id)?;
            this.state.changed(Change::Cities);
            this.state
                .diplomacy
                .city_reports
                .retain(|r| r.city != city_id);
            this.state.board.canal_centers.retain(|&p| p != city.plot);
            this.remove_reactors(|r| r.city == city_id);
            this.state.parks.retain(|p| p.city != city_id);
            for &p in &city.territory {
                if this.state.board.city_owner[p.index()] == city_id {
                    this.plot_sight(p, this.state.board.sight_owners(p), [PlayerId::NONE; 2]);
                    this.state.board.owner[p.index()] = PlayerId::NONE;
                    this.state.board.clear_improvement(p);
                    this.state.board.villages.remove(p.index());

                    this.state.board.city_owner[p.index()] = CityId::NONE;
                    let wonder = this.state.board.wonder[p.index()];
                    if wonder.is_some() {
                        this.state.board.clear_wonder_damage(wonder);
                        this.state.wonders_built[wonder.index()] = WonderStatus::Destroyed;
                        this.state.board.wonder[p.index()] = WonderKind::NONE;
                    }
                    this.plot_changed(p, true);
                }
            }
            let owner = this.state.players.get_mut(city.owner).unwrap();
            owner.detach_city_sites(&city);
            for &did in &city.districts {
                this.remove_district(did);
            }
            this.detach_city(city_id, city.owner, false);
            this.clear_holy_city(city_id);
            // The previous majority belongs to the destroyed city. A new
            // settlement inherits the holy coordinates alone.
            if this
                .state
                .congress
                .last_holy_majorities
                .iter()
                .any(|e| e.0 == city.plot)
            {
                this.edit_congress(|congress| {
                    congress.last_holy_majorities.retain(|e| e.0 != city.plot)
                });
            }
            this.plot_changed(city.plot, true);
            Some(city)
        })
    }

    // --- Board mutations ---

    pub fn set_fallout(&mut self, plot: PlotId, duration: u32) {
        self.operation(|this| {
            this.state.fallout.retain(|(p, _)| *p != plot);
            if duration > 0 {
                this.state.fallout.push((plot, this.state.turn + duration));
            }
            this.plot_changed(plot, true);
        })
    }

    pub fn fire_silo(&mut self, plot: PlotId) {
        self.operation(|this| {
            this.state.fired_silos.push(plot);
            this.plot_changed(plot, true);
        })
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
        self.operation(|this| {
            this.state.board.route[plot.index()] = tier;
            this.state.board.route_pillaged.remove(plot.index());
            // Standard 44, 296484. A trader laying a distant road does
            // not cancel the scout's wait for tomorrow's rainforest step.
            this.state.waypoints.retain(|(unit, steps)| {
                if this.state.units.get(*unit).is_some_and(|u| u.plot == plot)
                    || steps.iter().any(|p| p.plot == plot)
                {
                    return false;
                }
                true
            });
            this.plot_changed(plot, false);
        })
    }

    pub fn set_river(&mut self, a: PlotId, dir: Direction) {
        self.operation(|this| {
            let neighbor = this.state.board.geometry.neighbor(a, dir);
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
            this.state.board.river_mask[a.index()] |= dir.bit();
            this.state.board.refresh_fresh_water(a);
            this.plot_changed(a, true);
            if let Some(b) = neighbor {
                this.state.board.river_mask[b.index()] |= dir.opposite().bit();
                this.state.board.refresh_fresh_water(b);
                this.plot_changed(b, true);
            }
        })
    }

    pub fn set_cliff(&mut self, a: PlotId, dir: Direction) {
        self.operation(|this| {
            if let Some(b) = this.state.board.geometry.neighbor(a, dir) {
                this.state.board.cliff_mask[a.index()] |= dir.bit();
                this.state.board.cliff_mask[b.index()] |= dir.opposite().bit();
                this.plot_changed(b, true);
                this.plot_changed(a, true);
            }
        })
    }

    pub fn set_continent(&mut self, plot: PlotId, continent: u8) {
        self.operation(|this| {
            this.state.board.continent[plot.index()] = continent;
            this.plot_changed(plot, true);
        })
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
        self.operation(|this| {
            let holy = religion.holy_city;
            let id = this.register_religion(religion);
            this.edit_city(holy, |c| c.found_religion(id));
            id
        })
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
        self.operation(|this| {
            assert!(
                this.state
                    .available_religions()
                    .any(|kind| kind == identity.kind())
            );
            this.state.religion_identities.push(identity);
            let id = ReligionId::from_index(this.state.religions.slot_count());
            religion.id = id;
            let founder = religion.founder;
            let holy = religion.holy_city;
            let mut order = [None; 4];
            religion.update_order(&mut order);
            this.state.religions.insert(religion);
            this.state.changed(Change::Player(founder));
            if let Some(p) = this.state.players.get_mut(founder) {
                p.facts.religion = Some(id);
                p.religion_progress.belief_order = order;
                p.religion_progress.founded_turn = Some(this.state.turn);
                p.religion_progress.holy_plot = this.state.cities.get(holy).map(|c| c.plot);
            }
            if let Some(city) = this.state.cities.get(holy) {
                this.remember_moment(
                    founder,
                    crate::state::MomentKey::ReligionFounded(id, city.plot),
                );
            }
            id
        })
    }

    pub fn edit_religion(&mut self, id: ReligionId, change: impl FnOnce(&mut Religion)) {
        self.operation(|this| {
            for i in 0..this.state.players.slot_count() {
                this.state.changed(Change::Player(PlayerId::from_index(i)));
            }
            if let Some(religion) = this.state.religions.get_mut(id) {
                change(religion);
                if let Some(p) = this.state.players.get_mut(religion.founder) {
                    religion.update_order(&mut p.religion_progress.belief_order);
                }
            }
        })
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
        self.operation(|this| {
            let result = edit(&mut this.state.congress);
            this.runtime.changes.supply_changed = true;
            this.state.changed(Change::Congress);
            result
        })
    }

    pub fn set_emergency_access(&mut self, a: PlayerId, b: PlayerId, open: bool) {
        self.operation(|this| {
            let old = this.state.diplomacy.get(a, b);
            this.state.diplomacy.emergency_access(a, b, open);
            this.alliance_sight(a, b, old);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
        })
    }
    pub fn set_alliance_points(&mut self, a: PlayerId, b: PlayerId, points: i32) {
        self.operation(|this| {
            let old = this.state.diplomacy.get(a, b);
            this.state.diplomacy.set_alliance_points(a, b, points);
            this.alliance_sight(a, b, old);
            // Ordinary progress cannot change the shared sight graph.
            if old.alliance_level(this.state.game_speed())
                != this
                    .state
                    .diplomacy
                    .get(a, b)
                    .alliance_level(this.state.game_speed())
            {
                this.state.waypoints.clear();
                this.runtime
                    .changes
                    .diplomacy_changed(&mut this.state.derived, a, b);
            }
        })
    }

    pub fn add_deal(&mut self, deal: crate::state::diplomacy::Deal) {
        self.operation(|this| {
            let (a, b) = (deal.from, deal.to);
            let active = deal.active;
            let alliance = deal.terms.alliance.is_some();
            if active && (deal.terms.friendship || alliance) {
                this.declaration(a, b, deal.terms.friendship, alliance);
            }
            this.state.diplomacy.deals.push(deal);
            if active {
                let old = this.state.diplomacy.get(a, b);
                this.state.diplomacy.refresh_agreements(a, b);
                this.alliance_sight(a, b, old);
                if alliance {
                    // Agreements::Enact calls SetHasAllied on the recipient.
                    this.pact_signal(b, a, true);
                    this.expel_allied_spies(a, b);
                }
            }
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
        })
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
        self.operation(|this| {
            let d = &mut this.state.diplomacy.deals[index];
            d.terms.exchange_order.extend(kind);
            let (a, b) = (d.from, d.to);
            assert!(d.active && (payer == a || payer == b));
            edit(if payer == a {
                &mut d.terms.give
            } else {
                &mut d.terms.request
            });
            this.state.diplomacy.refresh_agreements(a, b);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
        })
    }

    pub fn remove_deal(&mut self, index: usize) -> crate::state::diplomacy::Deal {
        self.operation(|this| {
            let deal = this.state.diplomacy.deals.remove(index);
            let (a, b) = (deal.from, deal.to);
            if deal.active {
                let old = this.state.diplomacy.get(a, b);
                this.state.diplomacy.refresh_agreements(a, b);
                this.alliance_sight(a, b, old);
                // IndividualSetHasAllied displaces on expiry too. An agent
                // already traveling at ratification can have arrived since.
                if deal.terms.alliance.is_some() && !this.state.diplomacy.get(a, b).alliance {
                    // DiplomaticRelations expires alliances in seat order.
                    this.pact_signal(a.min(b), a.max(b), false);
                    this.expel_allied_spies(a, b);
                }
            }
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
            deal
        })
    }

    pub fn set_met(&mut self, a: PlayerId, b: PlayerId) {
        self.operation(|this| {
            if !this.state.diplomacy.has_met(a, b) {
                this.state.diplomacy.set_met(a, b, this.state.turn);
                for (major, minor) in [(a, b), (b, a)] {
                    this.age_opinion(major, minor);
                    if this
                        .state
                        .players
                        .get(minor)
                        .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
                        && this.state.players.get(major).is_some_and(|p| {
                            p.kind == crate::state::PlayerKind::Major
                                && p.envoys_available > 0
                                && p.envoys_considered
                        })
                    {
                        this.edit_player(major, |player| player.envoys_considered = false);
                    }
                }
                this.state.waypoints.clear();
                this.runtime
                    .changes
                    .diplomacy_changed(&mut this.state.derived, a, b);
            }
        })
    }

    pub fn set_open_borders(&mut self, host: PlayerId, visitor: PlayerId, open: bool) {
        self.operation(|this| {
            this.state.diplomacy.set_open_borders(host, visitor, open);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, host, visitor);
        })
    }

    pub fn add_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        self.operation(|this| {
            let old = this.state.suzerain(city_state);
            this.credit_envoys(sender, city_state, delta);
            this.update_patron_sight(city_state, old);
        })
    }
    fn update_patron_sight(&mut self, minor: PlayerId, old: Option<PlayerId>) {
        self.operation(|this| {
            let new = this.state.suzerain(minor);
            if old != new {
                if let Some(p) = old {
                    this.state.changed(Change::Player(p));
                    this.change_shared_sight(minor, p, false);
                }
                if let Some(p) = new {
                    this.state.changed(Change::Player(p));
                    this.change_shared_sight(minor, p, true);
                }
            }
        })
    }
    /// For influence resolution, which aligns wars and returns a levy
    /// between the outgoing and incoming sight changes.
    pub fn credit_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        self.operation(|this| {
            this.state.diplomacy.add_envoys(sender, city_state, delta);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, sender, city_state);
        })
    }

    pub fn remove_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        self.operation(|this| {
            let old = this.state.suzerain(city_state);
            this.debit_envoys(sender, city_state, n);
            this.update_patron_sight(city_state, old);
        })
    }
    pub fn debit_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        self.operation(|this| {
            this.state.diplomacy.remove_envoys(sender, city_state, n);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, sender, city_state);
        })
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
        derived.changed(Change::Relations(a, b));
        self.supply_changed = true;

        for id in [a, b] {
            if id.is_some() {
                self.diplomacy.insert(id.index());
            }
        }
    }
}

impl WorldMut<'_> {
    fn include_movement_class(&mut self, id: UnitId) {
        if let Some(map) = self.runtime.map.get_mut()
            && let Some(u) = self.state.units().get(id)
        {
            crate::movement::navigation::LiveMap::include_unit(map, self.rules, self.state, u);
        }
    }
    fn unit_placed(&mut self, id: UnitId, from: Option<PlotId>, to: PlotId, scout: bool) {
        self.operation(|this| {
            let rt = &mut *this.runtime;
            this.state.changed(Change::Unit {
                id,
                from,
                to: Some(to),
            });
            if !rt.is_live() {
                return;
            }
            this.settle();
            this.include_movement_class(id);
            let u = *this.unit(id);
            crate::engine::arrivals::arrive(this, Some((id, u.owner)), from, to);
            visibility::units::unit(this, u, from.is_some_and(|p| p.is_some()), true, scout);
        })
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
        self.settle();
        if self.runtime.is_live() {
            let r = self.rules;
            let mask = visibility::recipients(r, self.state(), BitMask64::bit(owner.index()));
            visibility::refresh_changed(self, mask, BitMask64::EMPTY);
        }
    }
}
