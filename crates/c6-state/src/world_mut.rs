//! Closed write barrier (`WorldMut`) over `GameState`.
//! Every entity/board mutation passes through here and emits exact `Delta` records,
//! guaranteeing `SimRuntime` derived caches can never drift out of sync.

mod air;
mod espionage;
mod player;
mod structures;
pub use player::PlayerEdit;
mod orders;
mod trade;
mod tribes;
use crate::air::Base;
use crate::{
    board::RememberedPlot,
    delta::{Delta, DeltaLog},
    entities::{BarbarianCamp, City, District, Phase, Player, Religion, TradeRoute, Unit, Victory},
    game::GameState,
};
use c6_core::{
    BeliefId, CityId, Direction, DistrictId, EntityId, ImprovementKind, NaturalWonderKind,
    PlayerId, PlotId, ReligionId, ResourceKind, Rng, RouteTier, TradeRouteId, UnitId, WonderKind,
};
use c6_rules::{Era, Feature, GreatPersonClass, Terrain};

pub struct WorldMut<'a> {
    state: &'a mut GameState,
    deltas: &'a mut DeltaLog,
}

impl<'a> WorldMut<'a> {
    #[inline]
    pub(crate) fn new(state: &'a mut GameState, deltas: &'a mut DeltaLog) -> Self {
        Self { state, deltas }
    }

    #[inline]
    pub fn state(&self) -> &GameState {
        self.state
    }

    #[inline]
    pub fn gameplay_rng(&mut self) -> &mut Rng {
        self.deltas.push(Delta::GameplayRngAccessed);
        &mut self.state.rng.gameplay
    }

    #[inline]
    pub fn map_rng(&mut self) -> &mut Rng {
        self.deltas.push(Delta::MapRngAccessed);
        &mut self.state.rng.map
    }

    #[inline]
    pub fn policy_rng(&mut self) -> &mut Rng {
        self.deltas.push(Delta::PolicyRngAccessed);
        &mut self.state.rng.policy
    }

    // --- Turn / Phase / Global ---

    pub fn set_turn(&mut self, turn: u32) {
        if self.state.turn != turn {
            self.state.fired_silos.clear();
            self.state.fallout.retain(|&(plot, until)| {
                if until <= turn {
                    self.deltas.push(Delta::PlotChanged { plot });
                }
                until > turn
            });
        }
        self.state.turn = turn;
        self.deltas.push(Delta::TurnChanged);
    }

    pub fn set_active_player(&mut self, player: PlayerId) {
        self.state.active_player = player;
        self.deltas.push(Delta::PhaseChanged);
    }

    pub fn set_phase(&mut self, phase: Phase) {
        self.state.phase = phase;
        self.deltas.push(Delta::PhaseChanged);
    }

    pub fn set_victory(&mut self, victory: Victory) {
        self.state.victory = Some(victory);
        self.state.phase = Phase::Finished;
        self.deltas.push(Delta::PhaseChanged);
    }

    pub fn set_world_era(&mut self, era: Era) {
        if self.state.world_era == era {
            return;
        }
        self.state.world_era = era;
        self.state.era_start_turn = self.state.turn;
        self.state.era_transition_turn = None;
        self.deltas.push(Delta::EraChanged);
    }

    pub fn schedule_era_transition(&mut self, turn: u32) {
        if self.state.era_transition_turn.is_none() {
            self.state.era_transition_turn = Some(turn);
            self.deltas.push(Delta::EraTransitionScheduled);
        }
    }

    // --- Players ---

    /// Older saves may predate appended catalog entries. Existing IDs are stable.
    pub fn extend_catalog(&mut self, rules: &c6_rules::CompiledRules) {
        for (_, p) in self.state.players.iter_mut() {
            p.tech_progress
                .resize(p.tech_progress.len().max(rules.techs.len()), 0);
            p.civic_progress
                .resize(p.civic_progress.len().max(rules.civics.len()), 0);
            p.strategic_stock
                .resize(p.strategic_stock.len().max(rules.resources.len()), 0);
            p.unit_counts
                .resize(p.unit_counts.len().max(rules.units.len()), 0);
        }
        if self.state.wonders_built.len() < rules.wonders.len() {
            self.state
                .wonders_built
                .resize(rules.wonders.len(), CityId::NONE);
        }
        self.deltas.push(Delta::FullRebuild);
    }

    pub fn add_player(&mut self, mut player: Player) -> PlayerId {
        let id = PlayerId::from_index(self.state.players.slot_count());
        player.id = id;
        if player.kind == crate::entities::PlayerKind::Major {
            self.state.starting_majors = self.state.starting_majors.saturating_add(1);
        }
        let inserted = self.state.players.insert(player);
        debug_assert_eq!(id, inserted);
        self.state.diplomacy.ensure_player(id);
        self.deltas.push(Delta::PlayerAdded { player: id });
        // Keep tourism vectors sized to player count.
        let n = self.state.players.slot_count();
        for (_, p) in self.state.players.iter_mut() {
            p.cumulative_tourism.resize(n, 0);
        }
        self.deltas.push(Delta::FullRebuild);
        id
    }

    pub fn set_treasury(&mut self, player: PlayerId, balance: i64, amenity_loss: u16) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        p.gold = balance;
        p.bankruptcy_amenities = amenity_loss;
        self.deltas.push(Delta::TreasuryChanged { player });
    }

    pub fn edit_age(&mut self, id: PlayerId, update: impl FnOnce(&mut crate::AgeProgress)) {
        let Some(p) = self.state.players.get_mut(id) else {
            return;
        };
        update(&mut p.ages);
        self.deltas.push(Delta::AgeChanged { player: id });
    }

    pub fn update_player_sight(
        &mut self,
        player: PlayerId,
        mut update: impl FnMut(
            &mut Player,
            &crate::board::Board,
            &c6_core::EntityStore<DistrictId, District>,
        ),
    ) {
        let board = &self.state.board;
        let districts = &self.state.districts;
        if let Some(p) = self.state.players.get_mut(player) {
            update(p, board, districts);
            self.deltas.push(Delta::FogUpdated { player });
        }
    }

    pub fn mark_map_surveyed(&mut self, player: PlayerId) {
        self.deltas.push(Delta::MapSurveyed { player });
    }

    pub fn remember_plot(&mut self, player: PlayerId, plot: PlotId, snapshot: RememberedPlot) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.discovered.insert(plot.index());
            p.remembered[plot.index()] = snapshot;
            self.deltas.push(Delta::FogUpdated { player });
        }
    }

    // --- Units ---

    pub fn spawn_unit(&mut self, mut unit: Unit) -> UnitId {
        let id = UnitId::from_index(self.state.units.slot_count());
        unit.id = id;
        let owner = unit.owner;
        let plot = unit.plot;
        let inserted = self.state.units.insert(unit);
        debug_assert_eq!(id, inserted);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.units.push(id);
        }
        self.deltas.push(Delta::UnitSpawned { id, owner, plot });
        id
    }

    pub fn break_escort(&mut self, id: UnitId) {
        if let Some(partner) = self.state.units.get(id).and_then(|u| u.escort) {
            self.edit_unit(id, |u| u.escort = None);
            self.edit_unit(partner, |u| u.escort = None);
        }
    }

    pub fn link_escort(&mut self, first: UnitId, second: UnitId) {
        let (Some(a), Some(b)) = (self.state.units.get(first), self.state.units.get(second)) else {
            return;
        };
        if first == second
            || a.owner != b.owner
            || a.plot != b.plot
            || a.escort.is_some()
            || b.escort.is_some()
        {
            return;
        }
        let remaining = a.movement.min(b.movement);
        let start = a.movement_start.min(b.movement_start);
        let exit = a.exit_cost.max(b.exit_cost);
        let moved = a.has_moved || b.has_moved;
        for (id, other) in [(first, second), (second, first)] {
            self.edit_unit(id, |u| {
                u.escort = Some(other);
                u.movement = remaining;
                u.movement_start = start;
                u.has_moved = moved;
                u.exit_cost = exit;
                u.standing_order = crate::StandingOrder::None;
            });
        }
    }

    pub fn move_unit(&mut self, id: UnitId, to: PlotId) {
        self.break_escort(id);
        self.move_one(id, to);
    }

    pub fn move_formation(&mut self, id: UnitId, to: PlotId) {
        if let Some(partner) = self.state.units.get(id).and_then(|u| u.escort) {
            self.move_one(partner, to);
        }
        self.move_one(id, to);
    }

    fn move_one(&mut self, id: UnitId, to: PlotId) {
        let (owner, from) = {
            let u = self.state.units.get_mut(id).expect("live unit");
            let from = u.plot;
            u.plot = to;
            (u.owner, from)
        };
        if from != to {
            if !self.state.waypoints.is_empty() {
                self.take_waypoints(id);
            }
            if !self.state.flights.is_empty() {
                self.move_aircraft(id, to);
            }
            self.deltas.push(Delta::UnitMoved {
                id,
                owner,
                from,
                to,
            });
        }
    }

    /// Mutate transient unit fields (HP, movement, attacks, orders) without changing plot/owner.
    #[inline]
    pub fn edit_unit(&mut self, id: UnitId, f: impl FnOnce(&mut Unit)) {
        if let Some(u) = self.state.units.get_mut(id) {
            let old_plot = u.plot;
            let old_owner = u.owner;
            let old_kind = u.kind;
            let old_order = u.standing_order;
            let old_promotions = u.promotions;
            f(u);
            if old_kind != u.kind || old_promotions != u.promotions {
                self.deltas.push(Delta::SightChanged { owner: old_owner });
            }
            debug_assert_eq!(u.plot, old_plot, "use WorldMut::move_unit to change plot");
            debug_assert_eq!(
                u.owner, old_owner,
                "use WorldMut::transfer_unit to change owner"
            );
            self.deltas.push(Delta::UnitChanged {
                id,
                owner: old_owner,
            });
            if old_order != u.standing_order && !self.state.waypoints.is_empty() {
                self.take_waypoints(id);
            }
        }
    }

    pub fn transfer_unit(&mut self, id: UnitId, new_owner: PlayerId) {
        self.break_escort(id);
        let (old_owner, plot, tribe) = {
            let u = self.state.units.get_mut(id).expect("live unit");
            let old = u.owner;
            let tribe = if old != new_owner {
                u.tribe.take()
            } else {
                None
            };
            u.owner = new_owner;
            (old, u.plot, tribe)
        };
        if let Some(tribe) = tribe {
            self.leave_tribe(tribe, id);
        }
        if old_owner != new_owner {
            self.take_waypoints(id);
            self.destroy_base(Base::Carrier(id));
            if let Some(old_p) = self.state.players.get_mut(old_owner) {
                old_p.units.retain(|&uid| uid != id);
            }
            if let Some(new_p) = self.state.players.get_mut(new_owner) {
                new_p.units.push(id);
            }
            self.deltas.push(Delta::UnitRemoved {
                id,
                owner: old_owner,
                plot,
            });
            self.deltas.push(Delta::UnitSpawned {
                id,
                owner: new_owner,
                plot,
            });
        }
    }

    pub fn remove_unit(&mut self, id: UnitId) -> Option<Unit> {
        self.break_escort(id);
        let unit = self.state.units.remove(id)?;
        // Plunder, disbanding and destruction all end the Trader's route.
        let route = self
            .state
            .trade_routes
            .iter()
            .find_map(|(rid, r)| (r.trader_unit == id).then_some(rid));
        if let Some(rid) = route {
            self.remove_trade_route(rid);
        }
        if let Some(tribe) = unit.tribe {
            self.leave_tribe(tribe, id);
        }
        self.take_waypoints(id);
        if !self.state.flights.is_empty() {
            self.state.flights.retain(|f| f.unit != id);
            self.destroy_base(Base::Carrier(id));
        }
        if let Some(p) = self.state.players.get_mut(unit.owner) {
            p.units.retain(|&uid| uid != id);
            p.tourism.bands.retain(|b| b.unit != id);
        }
        self.deltas.push(Delta::UnitRemoved {
            id,
            owner: unit.owner,
            plot: unit.plot,
        });
        Some(unit)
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
        debug_assert_eq!(id, inserted);
        for p in territory {
            self.state.board.owner[p.index()] = owner;
            self.state.board.city_owner[p.index()] = id;
            self.deltas.push(Delta::PlotChanged { plot: p });
        }
        if let Some(p) = self.state.players.get_mut(owner) {
            p.cities.push(id);
            if p.cities.len() == 1 {
                p.home_continent = Some(self.state.board.continent(plot));
                if p.kind != crate::PlayerKind::FreeCities {
                    p.capital = id;
                    if p.original_capital.is_none() {
                        p.original_capital = id;
                    }
                }
            }
        }
        self.deltas.push(Delta::CityFounded { id, owner, plot });
        id
    }

    #[inline]
    pub fn create_park(&mut self, park: crate::works::Park) {
        self.state.parks.push(park);
        for plot in park.plots {
            self.deltas.push(Delta::PlotChanged { plot });
        }
    }

    pub fn edit_works(&mut self, city: CityId, edit: impl FnOnce(&mut Vec<crate::works::Work>)) {
        let Some(c) = self.state.cities.get_mut(city) else {
            return;
        };
        edit(&mut c.works);
        for work in &c.works {
            if let Some(relic) = work.relic {
                self.state.created_relics.insert(relic as usize);
            }
        }
        self.deltas.push(Delta::WorksChanged { city });
    }

    pub fn edit_city(&mut self, id: CityId, f: impl FnOnce(&mut City)) {
        if let Some(c) = self.state.cities.get_mut(id) {
            let owner = c.owner;
            let plot = c.plot;
            let previous = c.population;
            f(c);
            if c.population != previous {
                c.population_pressure(previous);
            }
            debug_assert_eq!(
                owner, c.owner,
                "use WorldMut::transfer_city to change owner"
            );
            debug_assert_eq!(plot, c.plot, "a city cannot move");
            self.deltas.push(Delta::CityChanged { city: id });
        }
    }

    pub fn claim_plot_for_city(&mut self, city_id: CityId, plot: PlotId) {
        let Some(city) = self.state.cities.get_mut(city_id) else {
            return;
        };
        let owner = city.owner;
        self.state.board.owner[plot.index()] = owner;
        self.state.board.city_owner[plot.index()] = city_id;
        if !city.territory.contains(&plot) {
            city.territory.push(plot);
        }
        self.deltas
            .push(Delta::CityTerritoryChanged { id: city_id, owner });
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_pending_capture(&mut self, pending: Option<crate::PendingCapture>) {
        if let Some(capture) = pending.or(self.state.pending_capture) {
            self.deltas
                .push(Delta::CaptureDecisionChanged { city: capture.city });
        }
        self.state.pending_capture = pending;
    }

    fn detach_city(&mut self, city_id: CityId, owner: PlayerId) {
        self.discard_city_sites(city_id);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.cities.retain(|&cid| cid != city_id);
            if p.capital == city_id {
                // FindandMovetoNewCapital keeps the first city in a population tie.
                let mut highest = 0;
                p.capital = CityId::NONE;
                for &id in &p.cities {
                    if let Some(c) = self.state.cities.get(id)
                        && !c.occupied
                        && c.population > highest
                    {
                        p.capital = id;
                        highest = c.population;
                    }
                }
            }
            p.unassign_governor(city_id);
            p.governors.sites.retain(|&(_, city, _)| city != city_id);
        }
        // A captured or razed city also loses every visiting ambassador.
        for (id, p) in self.state.players.iter_mut() {
            if id == owner {
                continue;
            }
            let assigned =
                p.governor_assignments[c6_rules::GovernorKind::Amani as usize] == city_id;
            let old_len = p.governors.sites.len();
            p.governors.sites.retain(|&(_, site, _)| site != city_id);
            if assigned {
                p.unassign_governor(city_id);
                self.deltas
                    .push(Delta::DiplomacyChanged { a: id, b: owner });
            }
            if assigned || old_len != p.governors.sites.len() {
                self.deltas.push(Delta::PlayerChanged { player: id });
            }
        }
        self.expel_city_spies(city_id);
        let routes: Vec<_> = self
            .state
            .trade_routes
            .iter()
            .filter(|(_, r)| r.origin == city_id || r.destination == city_id)
            .map(|(id, _)| id)
            .collect();
        for id in routes {
            self.cancel_trade_route(id);
        }
    }

    pub fn transfer_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        let (old_owner, plot, territory) = {
            let city = self.state.cities.get_mut(city_id).expect("live city");
            let old = city.owner;
            if old != new_owner {
                city.owner_before_occupation = None;
                city.identity.liberator = None;
                city.identity.fraction_q8 = 0;
                city.identity.rebelled_from = None;
                city.occupied = false;
            }
            city.owner = new_owner;
            (old, city.plot, city.territory.clone())
        };
        if old_owner == new_owner {
            return;
        }
        self.cancel_tribe_targets(city_id);
        self.destroy_city_air_bases(city_id);
        for p in territory {
            self.state.board.owner[p.index()] = new_owner;
            self.deltas.push(Delta::PlotChanged { plot: p });
        }
        self.detach_city(city_id, old_owner);
        if let Some(new_p) = self.state.players.get_mut(new_owner) {
            new_p.cities.push(city_id);
            new_p.alive = true;
            if new_p.cities.len() == 1 {
                new_p.home_continent = Some(self.state.board.continent(plot));
                if new_p.kind != crate::PlayerKind::FreeCities {
                    new_p.capital = city_id;
                }
            }
        }
        self.deltas.push(Delta::CityOwnerChanged {
            id: city_id,
            old_owner,
            new_owner,
            plot,
        });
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
        self.destroy_city_air_bases(city_id);
        let city = self.state.cities.remove(city_id)?;
        self.state.parks.retain(|p| p.city != city_id);
        for &p in &city.territory {
            if self.state.board.city_owner[p.index()] == city_id {
                self.state.board.owner[p.index()] = PlayerId::NONE;
                self.state.board.city_owner[p.index()] = CityId::NONE;
                let wonder = self.state.board.wonder[p.index()];
                if wonder.is_some() {
                    self.state.wonders_built[wonder.index()] = CityId::NONE;
                    self.state.board.wonder[p.index()] = WonderKind::NONE;
                }
                self.deltas.push(Delta::PlotChanged { plot: p });
            }
        }
        for &did in &city.districts {
            if let Some(d) = self.state.districts.remove(did)
                && self.state.board.district[d.plot.index()] == did
            {
                self.state.board.district[d.plot.index()] = DistrictId::NONE;
                self.deltas.push(Delta::SightOriginChanged { plot: d.plot });
            }
        }
        self.detach_city(city_id, city.owner);
        for (_, religion) in self.state.religions.iter_mut() {
            if religion.holy_city == city_id {
                religion.holy_city = CityId::NONE;
            }
        }
        self.deltas.push(Delta::CityRemoved {
            id: city_id,
            owner: city.owner,
            plot: city.plot,
        });
        Some(city)
    }

    // --- Board mutations ---

    pub fn set_fallout(&mut self, plot: PlotId, duration: u32) {
        self.state.fallout.retain(|(p, _)| *p != plot);
        if duration > 0 {
            self.state.fallout.push((plot, self.state.turn + duration));
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn fire_silo(&mut self, plot: PlotId) {
        self.state.fired_silos.push(plot);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn edit_arsenal(&mut self, player: PlayerId, update: impl FnOnce(&mut crate::Arsenal)) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        update(&mut p.arsenal);
        self.deltas.push(Delta::ArsenalChanged { player });
    }

    pub fn set_terrain(&mut self, plot: PlotId, terrain: Terrain, hills: bool) {
        let i = plot.index();
        self.state.board.terrain[i] = terrain;
        if hills {
            self.state.board.hills.insert(i);
        } else {
            self.state.board.hills.remove(i);
        }
        self.deltas.push(Delta::SightGeometryChanged);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn edit_climate(&mut self, update: impl FnOnce(&mut crate::climate::Climate)) {
        update(&mut self.state.climate);
        self.deltas.push(Delta::ClimateChanged);
    }

    pub fn set_feature(&mut self, plot: PlotId, feature: Feature) {
        if self.state.board.feature(plot) != feature
            && let Some(owner) = self.state.board.owner(plot)
            && self.state.players.iter().any(|(id, p)| {
                p.alive
                    && p.kind == crate::PlayerKind::Barbarian
                    && id != owner
                    && self.state.diplomacy.has_met(id, owner)
            })
        {
            // XP2 dispatches FeatureRemoved for any feature change and
            // records a separate forest placement on a woods change.
            self.edit_climate(|c| {
                c.removed_features += 1;
                c.planted_woods += i32::from(feature == Feature::Woods);
            });
        }
        self.state.board.feature[plot.index()] = feature;
        self.deltas.push(Delta::SightGeometryChanged);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_resource(&mut self, plot: PlotId, resource: ResourceKind) {
        self.state.board.resource[plot.index()] = resource;
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_natural_wonder(&mut self, plot: PlotId, wonder: NaturalWonderKind) {
        self.state.board.natural_wonder[plot.index()] = wonder;
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_improvement(&mut self, plot: PlotId, kind: ImprovementKind) {
        let i = plot.index();
        self.state.board.improvement[i] = kind;
        self.state.board.improvement_pillaged.remove(i);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_improvement_pillaged(&mut self, plot: PlotId, pillaged: bool) {
        let i = plot.index();
        if pillaged {
            self.state.board.improvement_pillaged.insert(i);
        } else {
            self.state.board.improvement_pillaged.remove(i);
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_route(&mut self, plot: PlotId, tier: RouteTier) {
        self.state.board.route[plot.index()] = tier;
        self.deltas.push(Delta::PlotChanged { plot });
    }

    /// Associate a floodplain with a named river. Unassigned floodplains
    /// cannot flood and are ineligible for Dams.
    pub fn set_floodplain(&mut self, plot: PlotId, river: u32, edges: u8) {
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

    pub fn set_river(&mut self, a: PlotId, dir: Direction) {
        if let Some(b) = self.state.board.geometry.neighbor(a, dir) {
            self.state.board.river_mask[a.index()] |= dir.bit();
            self.state.board.river_mask[b.index()] |= dir.opposite().bit();
            self.state.board.fresh_water.insert(a.index());
            self.state.board.fresh_water.insert(b.index());
            self.deltas.push(Delta::PlotChanged { plot: a });
            self.deltas.push(Delta::PlotChanged { plot: b });
        }
    }

    pub fn set_cliff(&mut self, a: PlotId, dir: Direction) {
        if let Some(b) = self.state.board.geometry.neighbor(a, dir) {
            self.state.board.cliff_mask[a.index()] |= dir.bit();
            self.state.board.cliff_mask[b.index()] |= dir.opposite().bit();
            self.deltas.push(Delta::PlotChanged { plot: b });
            self.deltas.push(Delta::PlotChanged { plot: a });
        }
    }

    pub fn set_camp_regions(&mut self, labels: Vec<u16>) {
        assert_eq!(labels.len(), self.state.board.plot_count());
        self.state.board.camp_regions = labels;
        self.deltas.push(Delta::RegionsChanged);
    }

    pub fn set_continent(&mut self, plot: PlotId, continent: u8) {
        self.state.board.continent[plot.index()] = continent;
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn recompute_fresh_water(&mut self) {
        self.state.board.recompute_fresh_water();
        self.deltas.push(Delta::FreshWaterChanged);
    }

    pub fn place_camp(&mut self, plot: PlotId, turn: u32) {
        if !self.state.board.camps.contains(plot.index()) {
            self.state.board.camps.insert(plot.index());
            self.state.camps.push(BarbarianCamp {
                plot,
                spawned_turn: turn,
                tribe: None,
            });
            self.deltas.push(Delta::PlotChanged { plot });
        }
    }

    pub fn place_village(&mut self, plot: PlotId) {
        self.state.board.villages.insert(plot.index());
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn take_village(&mut self, plot: PlotId) -> bool {
        if self.state.board.villages.remove(plot.index()) {
            self.deltas.push(Delta::PlotChanged { plot });
            true
        } else {
            false
        }
    }

    // --- Trade routes ---

    // --- Religion & Great People ---

    pub fn claim_pantheon(&mut self, player: PlayerId, belief: BeliefId) {
        self.state.pantheons_claimed.insert(belief.index());
        if let Some(p) = self.state.players.get_mut(player) {
            p.pantheon = Some(belief);
            self.deltas.push(Delta::ReligionChanged { player });
        }
    }

    pub fn remember_moment(&mut self, player: PlayerId, key: crate::MomentKey) -> bool {
        if self.state.history.contains(&(player, key)) {
            return false;
        }
        self.state.history.push((player, key));
        self.deltas.push(Delta::AgeChanged { player });
        true
    }

    pub fn insert_religion(&mut self, religion: Religion) -> ReligionId {
        let holy = religion.holy_city;
        let id = self.register_religion(religion);
        self.edit_city(holy, |c| c.found_religion(id));
        id
    }

    /// Register before the simulation processes the conversions at each holy site.
    pub fn register_religion(&mut self, mut religion: Religion) -> ReligionId {
        let id = ReligionId::from_index(self.state.religions.slot_count());
        religion.id = id;
        let founder = religion.founder;
        let holy = religion.holy_city;
        self.state.religions.insert(religion);
        self.deltas.push(Delta::ReligionChanged { player: founder });
        if let Some(p) = self.state.players.get_mut(founder) {
            p.religion = Some(id);
        }
        if let Some(city) = self.state.cities.get(holy) {
            self.remember_moment(founder, crate::MomentKey::ReligionFounded(id, city.plot));
        }
        id
    }

    pub fn edit_religion(&mut self, id: ReligionId, change: impl FnOnce(&mut Religion)) {
        if let Some(religion) = self.state.religions.get_mut(id) {
            change(religion);
            self.deltas.push(Delta::ReligionChanged {
                player: religion.founder,
            });
        }
    }

    pub fn bump_gp_threshold(&mut self, class: GreatPersonClass, delta: i32) {
        self.deltas.push(Delta::GreatPersonThresholdChanged);
        self.state.gp_thresholds[class as usize] =
            self.state.gp_thresholds[class as usize].saturating_add(delta);
    }

    // --- Diplomacy ---

    pub fn add_levy(&mut self, levy: crate::diplomacy::Levy) {
        self.deltas.push(Delta::DiplomacyChanged {
            a: levy.commander,
            b: levy.city_state,
        });
        self.state.diplomacy.levies.push(levy);
    }

    pub fn remove_levy(&mut self, index: usize) -> crate::diplomacy::Levy {
        let levy = self.state.diplomacy.levies.remove(index);
        self.deltas.push(Delta::DiplomacyChanged {
            a: levy.commander,
            b: levy.city_state,
        });
        levy
    }

    pub fn edit_congress(&mut self, update: impl FnOnce(&mut crate::congress::Congress)) {
        update(&mut self.state.congress);
        self.deltas.push(Delta::CongressChanged);
    }

    pub fn set_alliance_points(&mut self, a: PlayerId, b: PlayerId, points: i32) {
        let old = self.state.diplomacy.get(a, b);
        self.state.diplomacy.set_alliance_points(a, b, points);
        // Ordinary progress cannot change the shared sight graph.
        self.deltas.push(
            if old.alliance_level() != self.state.diplomacy.get(a, b).alliance_level() {
                Delta::DiplomacyChanged { a, b }
            } else {
                Delta::DiplomaticOpinionChanged { a, b }
            },
        );
    }

    pub fn add_deal(&mut self, deal: crate::diplomacy::Deal) {
        let (a, b) = (deal.from, deal.to);
        self.state.diplomacy.deals.push(deal);
        if deal.active {
            self.state.diplomacy.refresh_agreements(a, b);
            if deal.terms.alliance.is_some() {
                self.expel_allied_spies(a, b);
            }
        }
        self.deltas.push(Delta::DiplomacyChanged { a, b });
    }

    pub fn remove_deal(&mut self, index: usize) {
        let deal = self.state.diplomacy.deals.remove(index);
        let (a, b) = (deal.from, deal.to);
        if deal.active {
            self.state.diplomacy.refresh_agreements(a, b);
        }
        self.deltas.push(Delta::DiplomacyChanged { a, b });
    }

    pub fn set_met(&mut self, a: PlayerId, b: PlayerId) {
        if !self.state.diplomacy.has_met(a, b) {
            self.state.diplomacy.set_met(a, b);
            self.deltas.push(Delta::DiplomacyChanged { a, b });
        }
    }

    pub fn set_war(&mut self, a: PlayerId, b: PlayerId, at_war: bool) {
        let turn = self.state.turn;
        if at_war {
            for (sender, host) in [(a, b), (b, a)] {
                if let Some(p) = self.state.players.get(sender) {
                    let site = p.governor_assignments[c6_rules::GovernorKind::Amani as usize];
                    if site.is_some()
                        && self.state.cities.get(site).is_some_and(|c| c.owner == host)
                        && let Some(mut p) = self.player_mut(sender)
                    {
                        p.unassign_governor(site);
                    }
                }
            }
            // The attacked City-State blocks influence from the aggressor.
            if self
                .state
                .players
                .get(b)
                .is_some_and(|p| p.kind == crate::PlayerKind::CityState)
            {
                self.state.diplomacy.remove_envoys(a, b, u16::MAX);
            }
        }
        self.state.diplomacy.set_war(a, b, at_war, turn);
        self.deltas.push(Delta::DiplomacyChanged { a, b });
    }

    pub fn set_open_borders(&mut self, host: PlayerId, visitor: PlayerId, open: bool) {
        self.state.diplomacy.set_open_borders(host, visitor, open);
        self.deltas.push(Delta::DiplomacyChanged {
            a: host,
            b: visitor,
        });
    }

    pub fn add_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        self.state.diplomacy.add_envoys(sender, city_state, delta);
        self.deltas.push(Delta::DiplomacyChanged {
            a: sender,
            b: city_state,
        });
    }

    pub fn remove_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        self.state.diplomacy.remove_envoys(sender, city_state, n);
        self.deltas.push(Delta::DiplomacyChanged {
            a: sender,
            b: city_state,
        });
    }

    pub fn change_weariness(&mut self, a: PlayerId, b: PlayerId, amount: i32) {
        self.state.diplomacy.change_weariness(a, b, amount);
        self.deltas.push(Delta::DiplomaticOpinionChanged { a, b });
    }

    pub fn add_grievances(&mut self, against: PlayerId, victim: PlayerId, amount: i32) {
        self.state.diplomacy.add_grievances(against, victim, amount);
        self.deltas.push(Delta::DiplomaticOpinionChanged {
            a: against,
            b: victim,
        });
    }
}
