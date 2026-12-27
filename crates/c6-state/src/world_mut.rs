//! Closed write barrier (`WorldMut`) over `GameState`.
//! Every entity/board mutation passes through here and emits exact `Delta` records,
//! guaranteeing `SimRuntime` derived caches can never drift out of sync.

mod air;
mod grants;
pub use grants::UnitGrants;
mod archaeology;
mod coast;
mod disasters;
pub mod escorts;
mod espionage;
mod levy;
mod pantheon;
mod player;
mod regions;
mod retaliation;
mod structures;
pub use player::PlayerEdit;
mod orders;
mod terrain;
mod trade;
mod tribes;
mod victory;
mod war;
use crate::air::Base;
use crate::{
    board::RememberedPlot,
    delta::{Delta, DeltaLog},
    entities::{BarbarianCamp, City, District, Phase, Player, Religion, TradeRoute, Unit, Victory},
    game::{GameState, WonderStatus},
};
use c6_core::{
    CityId, Direction, DistrictId, EntityId, PlayerId, PlotId, ReligionId, Rng, RouteTier,
    TradeRouteId, UnitId, WonderKind,
};
use c6_rules::Era;
pub use war::TeamSetupError;

/// The sight publisher can change fog and memory only.
pub struct SightEdit<'a> {
    pub id: PlayerId,
    pub resources: crate::entities::ResourceVisibility,
    pub visible: &'a mut c6_core::BitSet,
    pub discovered: &'a mut c6_core::BitSet,
    pub detection: &'a mut c6_core::BitSet,
    pub remembered: &'a mut [RememberedPlot],
}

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
    pub fn gameplay_rng(&mut self) -> &mut c6_core::StockRng {
        self.deltas.push(Delta::GameplayRngAccessed);
        &mut self.state.rng.gameplay
    }

    #[inline]
    pub fn map_rng(&mut self) -> &mut c6_core::StockRng {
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
            p.income_fractions
                .tech
                .resize(p.tech_progress.len().max(rules.techs.len()), 0);
            p.income_fractions
                .civic
                .resize(p.civic_progress.len().max(rules.civics.len()), 0);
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
                .resize(rules.wonders.len(), WonderStatus::Unbuilt);
        }
        self.deltas.push(Delta::FullRebuild);
    }

    pub fn add_player(&mut self, mut player: Player) -> PlayerId {
        let id = PlayerId::from_index(self.state.players.slot_count());
        player.id = id;
        player.sync_spy_instances();
        if player.kind == crate::entities::PlayerKind::Major {
            if self.state.start_era() != Era::Ancient {
                player.ages.era_start_shift = 0;
            }
            player.team = c6_core::TeamId::new(id.raw());
            self.state.starting_majors = self.state.starting_majors.saturating_add(1);
        }
        let inserted = self.state.players.insert(player);
        self.state.exploration.push(Default::default());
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
        self.set_treasury_precise(player, balance.saturating_mul(64), amenity_loss);
    }

    pub fn set_treasury_precise(&mut self, player: PlayerId, balance: i64, amenity_loss: u16) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        p.gold = balance.div_euclid(64);
        p.income_fractions.gold = balance.rem_euclid(64) as u8;
        p.bankruptcy_amenities = amenity_loss;
        self.deltas.push(Delta::TreasuryChanged { player });
    }

    /// A historic moment (None) and a dedication quest are distinct awards
    /// even when triggered by the same action.
    pub fn award_era_score(
        &mut self,
        player: PlayerId,
        points: u32,
        dedication: Option<c6_rules::Dedication>,
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let total = p.ages.era_score.saturating_add(points);
        let points = total - p.ages.era_score;
        if points > 0 {
            p.ages.era_score = total;
            self.deltas.push(Delta::EraScoreAwarded {
                player,
                points,
                total,
                dedication,
            });
        }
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
            SightEdit<'_>,
            &crate::board::Board,
            &c6_core::EntityStore<DistrictId, District>,
        ),
    ) {
        let board = &self.state.board;
        let districts = &self.state.districts;
        let Some(resources) = self.state.resource_visibility(player) else {
            return;
        };
        if let Some(p) = self.state.players.get_mut(player) {
            let sight = SightEdit {
                id: p.id,
                resources,
                visible: &mut p.visible,
                discovered: &mut p.discovered,
                detection: &mut p.detection,
                remembered: &mut p.remembered,
            };
            update(sight, board, districts);
            self.reconcile_post_reports(player, false);
            self.deltas.push(Delta::FogUpdated { player });
        }
    }

    pub fn mark_map_surveyed(&mut self, player: PlayerId) {
        self.deltas.push(Delta::MapSurveyed { player });
    }

    pub fn remember_plot(&mut self, player: PlayerId, plot: PlotId, snapshot: RememberedPlot) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.discovered.insert(plot.index());
            let old = p.remembered[plot.index()];
            if old.district_city != snapshot.district_city || old.owner() != snapshot.owner() {
                p.trading_post_reports.retain(|&(_, site)| site != plot);
            }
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
        self.state.placements.arrive(id);
        debug_assert_eq!(id, inserted);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.attach_unit(id);
            self.state.had_units.insert(owner.index());
        }
        self.deltas.push(Delta::UnitSpawned { id, owner, plot });
        id
    }

    /// Only new replacement units carry capture provenance.
    pub fn record_capture(&mut self, id: UnitId, previous: PlayerId) {
        if let Some(u) = self.state.units.get(id) {
            self.state.placements.captured_from.push((id, previous));
            self.deltas.push(Delta::UnitChanged { id, owner: u.owner });
        }
    }

    pub fn move_unit(&mut self, id: UnitId, to: PlotId) {
        self.break_escort(id);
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
            self.state.placements.arrive(id);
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
            if u.hp >= Unit::MAX_HP
                && matches!(
                    u.standing_order,
                    crate::StandingOrder::FortifyUntilHealed | crate::StandingOrder::HeldHeal
                )
            {
                u.standing_order = crate::StandingOrder::None;
            }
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
            if old_order != u.standing_order
                && !self.state.waypoints.is_empty()
                && !matches!((old_order,u.standing_order),
                    (crate::StandingOrder::HeldMoveTo{destination:a,..},crate::StandingOrder::MoveTo{destination:b,..}) if a==b)
            {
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
            self.detach_levy(id);
            self.forget_capture(id);
            self.clear_unit_grants(id);
            self.take_waypoints(id);
            self.destroy_base(Base::Carrier(id));
            if let Some(old_p) = self.state.players.get_mut(old_owner) {
                old_p.detach_unit(id);
                old_p.tourism.bands.retain(|b| b.unit != id);
            }
            if let Some(new_p) = self.state.players.get_mut(new_owner) {
                new_p.attach_unit(id);
                self.state.had_units.insert(new_owner.index());
            }
            self.deltas.push(Delta::UnitRemoved {
                id,
                owner: old_owner,
                plot,
            });
            self.state.placements.arrive(id);
            self.deltas.push(Delta::UnitSpawned {
                id,
                owner: new_owner,
                plot,
            });
        }
    }

    pub fn remove_unit(&mut self, id: UnitId) -> Option<Unit> {
        let unit = self.remove_for_replacement(id)?;
        self.detach_levy(id);
        Some(unit)
    }

    /// Only a same-owner upgrade carries a levy contract to the new ID.
    pub fn remove_for_replacement(&mut self, id: UnitId) -> Option<Unit> {
        self.break_escort(id);
        let unit = self.state.units.remove(id)?;
        self.clear_unit_grants(id);
        self.release_archaeologist(id);
        self.forget_capture(id);
        self.state
            .placements
            .captured_from
            .retain(|(u, _)| *u != id);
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
            p.detach_unit(id);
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
            if let Some(old) = self.state.board.improvement_owner(p)
                && old != owner
            {
                self.deltas.push(Delta::SightChanged { owner: old });
            }
            self.state.board.annex(p, owner);
            self.state.board.city_owner[p.index()] = id;
            self.deltas.push(Delta::PlotChanged { plot: p });
        }
        if let Some(p) = self.state.players.get_mut(owner) {
            if matches!(
                p.kind,
                crate::PlayerKind::Major | crate::PlayerKind::CityState
            ) {
                p.start_plot.get_or_insert(plot);
            }
            p.cities.push(id);
            self.state.had_cities.insert(owner.index());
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
        self.register_city_regions(owner, plot);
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
        if let Some(old) = self.state.board.improvement_owner(plot)
            && old != owner
        {
            self.deltas.push(Delta::SightChanged { owner: old });
        }
        self.state.board.annex(plot, owner);
        self.state.board.city_owner[plot.index()] = city_id;
        if !city.territory.contains(&plot) {
            city.next_culture_plot = None;
            if city.plot != plot {
                city.plots_acquired = city.plots_acquired.saturating_add(1);
            }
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

    fn detach_city(&mut self, city_id: CityId, owner: PlayerId, transfer: bool) {
        self.discard_city_sites(city_id);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.cities.retain(|&cid| cid != city_id);
            if p.capital == city_id {
                // City::Manager::Transfer relocates the palace. Direct destruction
                // (including non-major conquests) does not select a new capital.
                p.capital = CityId::NONE;
                if transfer {
                    // FindandMovetoNewCapital keeps the first city in a population tie.
                    let mut highest = 0;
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
        self.forget_city_itineraries(city_id);
    }

    pub fn transfer_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        self.reassign_city(city_id, new_owner);
        self.revive(new_owner);
    }

    /// During liberation the city is created before OnCityLiberated
    /// restores the recipient and registers its victory requirements.
    pub fn reassign_city(&mut self, city_id: CityId, new_owner: PlayerId) {
        let (old_owner, plot, territory) = {
            let city = self.state.cities.get_mut(city_id).expect("live city");
            let old = city.owner;
            if old != new_owner {
                // Transfer destroys the old trade component. The new
                // owner may receive a post via acquisition effects.
                city.trading_posts = Default::default();
                city.foreign_routes_passing_through = 0;
                city.owner_before_occupation = None;
                city.identity.liberator = None;
                city.identity.fraction_q8 = 0;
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
        self.transfer_reactor(city_id);
        self.cancel_tribe_targets(city_id);
        self.destroy_city_air_bases(city_id);
        self.end_assignments(city_id, None);
        for p in territory {
            let b = &mut self.state.board;
            b.owner[p.index()] = new_owner;
            // City transfers preserve the previous owner's pillage flags.
            if b.improvement_owner(p) == Some(old_owner) {
                b.improvement_owner[p.index()] = new_owner;
            } else if b.improvement(p).is_some() {
                if let Some(owner) = b.improvement_owner(p) {
                    self.deltas.push(Delta::SightChanged { owner });
                }
                b.clear_improvement(p);
            }
            self.deltas.push(Delta::PlotChanged { plot: p });
        }
        self.detach_city(city_id, old_owner, true);
        self.check_occupation_claim(old_owner, new_owner);
        self.register_city_regions(new_owner, plot);
        if let Some(new_p) = self.state.players.get_mut(new_owner) {
            new_p.cities.push(city_id);
            self.state.had_cities.insert(new_owner.index());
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
        self.end_assignments(city_id, None);
        let city = self.state.cities.remove(city_id)?;
        self.remove_reactors(|r| r.city == city_id);
        self.state.parks.retain(|p| p.city != city_id);
        for &p in &city.territory {
            if self.state.board.city_owner[p.index()] == city_id {
                if let Some(owner) = self
                    .state
                    .board
                    .improvement_owner(p)
                    .filter(|&p| p != city.owner)
                {
                    self.deltas.push(Delta::SightChanged { owner });
                }
                self.state.board.owner[p.index()] = PlayerId::NONE;
                self.state.board.clear_improvement(p);
                self.state.board.villages.remove(p.index());
                self.state.board.city_owner[p.index()] = CityId::NONE;
                let wonder = self.state.board.wonder[p.index()];
                if wonder.is_some() {
                    self.state.wonders_built[wonder.index()] = WonderStatus::Destroyed;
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
        self.detach_city(city_id, city.owner, false);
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

    pub fn set_route(&mut self, plot: PlotId, tier: RouteTier) {
        self.state.board.route[plot.index()] = tier;
        self.state.board.route_pillaged.remove(plot.index());
        self.deltas.push(Delta::PlotChanged { plot });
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
        self.state.board.fresh_water.insert(a.index());
        self.deltas.push(Delta::PlotChanged { plot: a });
        if let Some(b) = neighbor {
            self.state.board.river_mask[b.index()] |= dir.opposite().bit();
            self.state.board.fresh_water.insert(b.index());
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

    pub fn set_continent(&mut self, plot: PlotId, continent: u8) {
        self.state.board.continent[plot.index()] = continent;
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn recompute_fresh_water(&mut self) {
        self.state.board.recompute_fresh_water();
        self.deltas.push(Delta::FreshWaterChanged);
    }

    // --- Religion & Great People ---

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

    // --- Diplomacy ---

    pub fn edit_quests(&mut self, update: impl FnOnce(&mut crate::quests::Quests)) {
        update(&mut self.state.quests);
        self.deltas.push(Delta::QuestsChanged);
    }

    pub fn edit_intelligence(
        &mut self,
        update: impl FnOnce(&mut crate::intelligence::Intelligence),
    ) {
        update(&mut self.state.intelligence);
        self.deltas.push(Delta::IntelligenceChanged);
    }

    pub fn edit_congress(&mut self, update: impl FnOnce(&mut crate::congress::Congress)) {
        update(&mut self.state.congress);
        self.deltas.push(Delta::CongressChanged);
    }

    pub fn set_emergency_access(&mut self, a: PlayerId, b: PlayerId, open: bool) {
        self.state.diplomacy.emergency_access(a, b, open);
        self.deltas.push(Delta::DiplomacyChanged { a, b });
    }
    pub fn set_alliance_points(&mut self, a: PlayerId, b: PlayerId, points: i32) {
        let old = self.state.diplomacy.get(a, b);
        self.state.diplomacy.set_alliance_points(a, b, points);
        // Ordinary progress cannot change the shared sight graph.
        self.deltas.push(
            if old.alliance_level(self.state.game_speed())
                != self
                    .state
                    .diplomacy
                    .get(a, b)
                    .alliance_level(self.state.game_speed())
            {
                Delta::DiplomacyChanged { a, b }
            } else {
                Delta::DiplomaticOpinionChanged { a, b }
            },
        );
    }

    pub fn add_deal(&mut self, deal: crate::diplomacy::Deal) {
        let (a, b) = (deal.from, deal.to);
        let active = deal.active;
        let alliance = deal.terms.alliance.is_some();
        self.state.diplomacy.deals.push(deal);
        if active {
            self.state.diplomacy.refresh_agreements(a, b);
            if alliance {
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
        // Public Relations modifies generation in both directions.
        // Per-turn decay and forgiveness consume the existing balance.
        let amount = if amount > 0 {
            use crate::congress::Target;
            let c = self.state.congress();
            match c
                .outcome(Target::Grievances(against))
                .or_else(|| c.outcome(Target::Grievances(victim)))
            {
                Some(true) => amount.saturating_mul(2),
                Some(false) => amount / 2,
                None => amount,
            }
        } else {
            amount
        };
        self.state.diplomacy.add_grievances(against, victim, amount);
        self.deltas.push(Delta::DiplomaticOpinionChanged {
            a: against,
            b: victim,
        });
    }
}
