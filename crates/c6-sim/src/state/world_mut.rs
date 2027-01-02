use crate::state::reports::AllianceSight;
use crate::{SimRuntime, visibility};
use c6_core::BitMask64;
use c6_core::DistrictId;

mod air;
mod archaeology;
mod cities;
mod city_combat;
mod city_effects;
mod climate;
mod coast;
mod congress;
mod disasters;
pub mod escorts;
mod espionage;
mod first_impressions;
mod grants;
mod great_people;
mod grievances;
mod levy;
mod opinion;
mod orders;
mod pantheon;
mod player;
mod player_actions;
mod player_facts;
#[cfg(test)]
mod player_tests;
mod production;
mod regions;
mod religion;
mod retaliation;
mod sight;
mod structures;
mod terrain;
mod trade;
mod tribes;
mod unit_actions;
mod units;
mod victory;
mod war;
mod war_history;
mod works;
use crate::state::air::Base;
use crate::state::{
    board::RememberedPlot,
    entities::{BarbarianCamp, City, District, Phase, Player, Religion, TradeRoute, Victory},
    game::{GameState, WonderStatus},
    reports::SightImprovement,
};
use c6_core::{
    CityId, Direction, EntityId, PlayerId, PlotId, ReligionId, RouteTier, StockRng, TradeRouteId,
    UnitId, WonderKind,
};
use c6_rules::Era;
pub use grants::UnitGrants;
pub use war::TeamSetupError;

/// Tracks which end-of-action rules (defeat, supply and treaties) apply.
#[derive(Default, Debug, Clone)]
pub(crate) struct Changes {
    pub eliminated: bool,
    pub supply: BitMask64,
    pub roster_changed: bool,
    pub diplomacy: c6_core::BitMask64,
}

pub struct WorldMut<'a> {
    state: &'a mut GameState,
    runtime: &'a mut SimRuntime,
}

impl<'a> WorldMut<'a> {
    pub(super) fn new(state: &'a mut GameState, runtime: &'a mut SimRuntime) -> Self {
        runtime.attach(state);
        Self { state, runtime }
    }
    pub(crate) fn reborrow(&mut self) -> WorldMut<'_> {
        WorldMut {
            state: self.state,
            runtime: self.runtime,
        }
    }
    pub fn rules(&self) -> &'static c6_rules::CompiledRules {
        self.state.rules()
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

    // Thermal Baths check ownership across city boundaries. Grand Bazaars
    // match the working city's local number even across player boundaries.
    fn nearby_amenity_buildings(&mut self, plot: PlotId, kind: c6_core::BuildingKind) {
        let local = self.board().city_owner(plot);
        for city in self
            .state
            .centers_near(plot, crate::economy::CITY_WORK_RADIUS as u16)
        {
            if Some(city) != local
                && self
                    .cities()
                    .get(city)
                    .unwrap()
                    .has_operating_building(kind)
            {
                self.state.local_income(city);
            }
        }
    }

    // CountLocalResourceTypes compares owner-local city IDs. The city's
    // own plots are handled by the ordinary territory update.
    fn nearby_resource_output(&mut self, plot: PlotId, kind: c6_core::ResourceKind) {
        use c6_rules::{CityState, ResourceClass};
        let class = self.rules().resource(kind).class;
        let local = self.board().city_owner(plot);
        for id in self
            .state
            .centers_near(plot, crate::economy::CITY_WORK_RADIUS as u16)
        {
            let c = self.cities().get(id).unwrap();
            if Some(id) == local || self.board().owner(plot) == Some(c.owner) {
                continue;
            }
            if (class == ResourceClass::Luxury
                && c.has_operating_building(c6_core::BuildingKind::GrandBazaar))
                || self
                    .state
                    .has_city_state_bonus(c.owner, CityState::Johannesburg)
            {
                self.state.local_income(id);
            } else if self.players().get(c.owner).unwrap().leader
                == Some(c6_rules::Leader::MenelikII)
                || (class == ResourceClass::Strategic
                    && self.state.has_city_state_bonus(c.owner, CityState::Taruga))
            {
                self.state.refresh_output(id);
            }
        }
    }

    // Attachment assigns the local ID used by neighboring cities.
    fn attached_resources(&mut self, territory: Vec<PlotId>) {
        for p in territory {
            if self.board().improvement(p).is_some()
                && let Some(kind) = self.board().resource(p)
            {
                self.nearby_resource_output(p, kind);
            }
        }
    }

    fn snow_output(&mut self, plot: PlotId) {
        if let Some(station) = self
            .state
            .operating_wonder_city(WonderKind::AmundsenScottResearchStation)
            && let Some(owner) = self.cities().get(station).map(|c| c.owner)
        {
            for id in self.state.centers_near(plot, 3) {
                if self.cities().get(id).unwrap().owner == owner {
                    self.state.refresh_output(id);
                }
            }
        }
    }

    fn extraction_changed(&mut self, plot: PlotId) {
        if self.board().feature(plot) == c6_rules::Feature::GeothermalFissure {
            self.nearby_amenity_buildings(plot, c6_core::BuildingKind::ThermalBath);
        }
        if let Some(kind) = self.board().resource(plot) {
            self.nearby_resource_output(plot, kind);
        }
        self.runtime.changes.supply.0 |= self.state.refresh_deposit(plot).0;
        // A Mahavihara can grant a technology even on a tile without a deposit.
        if self.board().improvement(plot).is_some_and(|k| {
            self.state.rules().improvement(k).city_state == Some(c6_rules::CityState::Nalanda)
        }) && let Some(owner) = self.board().owner(plot)
        {
            self.runtime.changes.supply.insert(owner.index());
        }
    }

    // Trade reads terrain, hazards, roads, portals, city domains and
    // refueling districts. Other edits update ordinary movement only.
    fn map_changed(&mut self, plot: PlotId, routes: bool) {
        self.state.trade_tile_changed(plot);
        self.land_use_changed(plot, routes);
    }

    fn land_use_changed(&mut self, plot: PlotId, routes: bool) {
        self.state.update_map_tile(plot);
        self.state.update_navigation(plot);
        if routes {
            self.invalidate_waypoints();
        }
        self.report_plot(plot);
    }

    fn report_plot(&mut self, plot: PlotId) {
        if !self.runtime.is_live() {
            return;
        }
        self.runtime.plot_reports[plot.index()] = visibility::plot_report(self.state, plot);
        self.refresh_viewers(plot);
    }

    fn refresh_viewers(&mut self, plot: PlotId) {
        let viewers = self.runtime.contacts.observers[plot.index()];
        visibility::refresh_memory(self, viewers, &[plot]);
    }
    fn plot_ownership_changed(
        &mut self,
        plot: PlotId,
        before: [PlayerId; 2],
        after: [PlayerId; 2],
    ) {
        if after[0] != before[0] && self.board().terrain(plot) == c6_rules::Terrain::Snow {
            self.snow_output(plot);
        }
        if !self.runtime.is_live() {
            return;
        }
        // Ownership can add sight before the general land-use update.
        self.runtime.plot_reports[plot.index()] = visibility::plot_report(self.state, plot);
        self.preserve_emergency_sites(plot, before[0], after[0]);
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
            if !expired.is_empty() {
                self.invalidate_waypoints();
                for plot in expired {
                    self.state.update_map_tile(plot);
                }
            }
            // Warlord's Throne, Citadel of Civilization and Bannockburn
            // expire even if nothing in the affected cities changed.
            let old = std::mem::replace(&mut self.state.turn, turn);
            let changed = |event, duration| {
                crate::modifiers::recent(old, event, duration)
                    != crate::modifiers::recent(turn, event, duration)
            };
            for i in 0..self.state.players.slot_count() {
                let id = PlayerId::from_index(i);
                if let Some(p) = self.state.players.get(id)
                    && (changed(p.city_captured_turn, 5)
                        || (p.leader == Some(c6_rules::Leader::JohnCurtin)
                            && (changed(p.war_received_turn, 10)
                                || changed(p.city_liberated_turn, 10)))
                        || (p.leader == Some(c6_rules::Leader::RobertTheBruce)
                            && changed(p.liberation_war_turn, 10)))
                {
                    self.state.player_output(id);
                }
            }
        }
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
        self.state.refresh_era_yields();
        for i in 0..self.board().plot_count() {
            let p = PlotId::from_index(i);
            if self.board().natural_wonder(p).is_some()
                || self.board().terrain(p) == c6_rules::Terrain::Mountain
                    && self
                        .board()
                        .owner(p)
                        .and_then(|id| self.state.players.get(id)?.leader)
                        == Some(c6_rules::Leader::Pachacuti)
            {
                self.state.refresh_nearby_yields(p);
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

    pub fn add_player(
        &mut self,
        name: String,
        kind: super::PlayerKind,
        government: c6_core::GovernmentKind,
    ) -> PlayerId {
        self.insert_player(self.state.new_player(name, kind, government))
    }

    pub(crate) fn insert_player(&mut self, mut player: Player) -> PlayerId {
        let id = player.id;
        for i in 0..player.espionage.spies.len() {
            player.place_spy_instance(i, 0);
        }
        if player.kind == crate::state::entities::PlayerKind::Major {
            if self.state.start_era() != Era::Ancient {
                player.facts.ages.era_start_shift = 0;
            }
            player.team = c6_core::TeamId::new(id.raw());
            self.state.starting_majors = self.state.starting_majors.saturating_add(1);
        }
        self.state.add_survey(&player);
        let inserted = self.state.players.insert(player);
        self.state.exploration.push(Default::default());
        debug_assert_eq!(id, inserted);
        self.state.diplomacy.ensure_player(id);
        self.state.index_minor(id, None);

        // Keep tourism vectors sized to player count.
        let n = self.state.players.slot_count();
        for (_, p) in self.state.players.iter_mut() {
            p.cumulative_tourism.resize(n, 0);
        }
        self.state.player_tables(id);
        self.refresh_unit_effects(id);
        self.state.envoy_thresholds(id);
        self.state.refresh_resource_knowledge(id);
        self.state.refresh_privileges(id);
        visibility::units::update_viewers(self, id);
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
        let old = std::mem::replace(&mut p.bankruptcy_amenities, amenity_loss);
        if old != amenity_loss {
            for city in p.cities.clone() {
                self.state
                    .change_amenities(city, i32::from(old) - i32::from(amenity_loss));
            }
        }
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

    // --- Cities & Districts ---

    pub fn insert_city(&mut self, mut city: City) -> CityId {
        let id = CityId::from_index(self.state.cities.slot_count());
        city.id = id;
        city.extra_palace_slots = if self.state.players.get(city.owner).unwrap().leader
            == Some(c6_rules::Leader::Mvemba)
        {
            4
        } else {
            0
        };
        if city.faiths.is_empty() {
            city.population_pressure(0);
        } else {
            city.update_majority();
        }
        let owner = city.owner;
        let plot = city.plot;
        let territory = city.territory.clone();
        let inserted = self.state.cities.insert(city);
        // TryAssignAllWorkers updates every neighbor of the working disk.
        self.state.board.initialize_appeal(plot, 4);
        self.state.board.set_center_domains(plot);
        self.state.link_city(id);
        debug_assert_eq!(id, inserted);
        for &p in &territory {
            self.preserve_religious_site(p);
            let before = self.state.board.sight_owners(p);
            let former = self.state.board.city_owner(p);
            self.state.board.annex(p, owner);
            self.plot_ownership_changed(p, before, self.state.board.sight_owners(p));
            self.state.board.city_owner[p.index()] = id;
            self.state.border_changed(p, former);
            self.extraction_changed(p);
            self.map_changed(p, true);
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
        self.state.update_loyalty_pressure(id);
        self.attached_resources(territory);
        self.update_open_air_museums(owner, Some(id), Some(plot));
        self.state.envoy_thresholds(owner);
        self.state.regional_reach(owner);
        self.state.city_tables(id);
        self.state.owned_yields(&[id]);
        if let Some(p) = self.state.players.get(owner) {
            let kind = p.kind;
            let mvemba = p.leader == Some(c6_rules::Leader::Mvemba);
            if kind == crate::state::PlayerKind::CityState {
                self.state.refresh_privileges(owner);
            }
            if mvemba {
                self.empire_effects_changed(owner, c6_rules::modifier::CityChange::Religion);
            }
            for i in self.state.cities.get(id).unwrap().buildings.iter_ones() {
                let b = &self.rules().buildings[i];
                if !b.empire_modifiers.is_empty()
                    || b.modifiers
                        .iter()
                        .any(|m| m.target == c6_rules::TargetKind::Player)
                {
                    self.state.player_effects_changed(
                        owner,
                        c6_rules::modifier::CityChange::EmpireBuilding(b.kind),
                    );
                }
            }
        }
        self.state.refresh_crossings(plot);
        self.restore_holy_city(plot, id);
        self.register_city_regions(owner, plot);
        id
    }

    #[inline]
    pub fn create_park(&mut self, park: crate::state::works::Park) {
        self.observe_land_use(park.founder, 0, 1);
        self.state.parks.push(park);
        self.state.local_income(park.city);
        for plot in park.plots {
            self.state.refresh_nearby_yields(plot);
            self.map_changed(plot, true);
        }
    }

    // UnitNearReligiousCity listens to movement, conquest and conversion.
    // Razing alone leaves the last attachment on stationary units.
    fn preserve_city_religious_sites(&mut self, city: CityId) {
        if let Some(c) = self.state.cities.get(city) {
            for plot in c.territory.clone() {
                self.preserve_religious_site(plot);
            }
        }
    }

    fn preserve_religious_site(&mut self, plot: PlotId) {
        let city = self.state.plot_faith(plot);
        let units: Vec<_> = self.state.units_at(plot).collect();
        let sites = &mut self.state.placements.religious_sites;
        for id in units {
            if !sites.iter().any(|&(u, _)| u == id) {
                sites.push((id, city));
            }
        }
    }

    pub fn claim_plot_for_city(&mut self, city_id: CityId, plot: PlotId) {
        self.preserve_religious_site(plot);
        let Some(city) = self.state.cities.get_mut(city_id) else {
            return;
        };
        let owner = city.owner;
        let before = self.state.board.sight_owners(plot);
        let submerged = self
            .state
            .board
            .submerged_land_domain
            .contains(plot.index());
        let former = self.state.board.city_owner(plot);
        let vacant = former.is_none()
            && city.plot != plot
            && self.state.board.improvement(plot).is_none()
            && self.state.board.district(plot).is_none()
            && self.state.board.wonder(plot).is_none()
            && self.state.board.landmark(plot).is_none()
            && self.state.board.resource(plot).is_none()
            && !(self.state.board.terrain(plot) == c6_rules::Terrain::Coast
                && city.has_operating_building(c6_core::BuildingKind::NavigationSchool));
        self.state.board.annex(plot, owner);

        self.state.board.city_owner[plot.index()] = city_id;
        if !city.territory.contains(&plot) {
            city.next_culture_plot = None;
            if city.plot != plot {
                city.plots_acquired = city.plots_acquired.saturating_add(1);
            }
            city.territory.push(plot);
        }
        self.state.border_changed(plot, former);
        // Trade ignores borders, but annexation clears a submerged tile's old domain.
        if submerged {
            self.state.trade_tile_changed(plot);
        }
        if self
            .board()
            .improvement(plot)
            .is_some_and(|k| self.state.rules().improvement(k).prevents_drought)
        {
            self.state.owned_yields(&[city_id]);
        } else if vacant {
            self.state.refresh_land_jobs(plot, city_id);
        } else {
            self.state.refresh_nearby_yields(plot);
        }
        // Each mountain adds food to Pachacuti's domestic routes before
        // the next citizen assignment, even on an unimproved claim.
        if vacant {
            if self.board().terrain(plot) == c6_rules::Terrain::Mountain
                && self.players().get(owner).and_then(|p| p.leader)
                    == Some(c6_rules::Leader::Pachacuti)
            {
                self.state.refresh_route_total(city_id);
            }
        } else {
            self.state.refresh_city_trade(city_id);
            self.state.regional_power(city_id);
        }
        self.plot_ownership_changed(plot, before, self.state.board.sight_owners(plot));
        if !vacant || self.board().feature(plot) == c6_rules::Feature::GeothermalFissure {
            self.extraction_changed(plot);
        }
        self.state.update_map_tile(plot);
        self.state.update_navigation(plot);
        self.invalidate_waypoints();
        // The ownership transition prepared the report before granting sight.
        if self.runtime.is_live() {
            self.refresh_viewers(plot);
        }
    }

    pub fn set_pending_capture(&mut self, pending: Option<crate::state::PendingCapture>) {
        self.state.pending_capture = pending;
    }

    fn detach_city(&mut self, city_id: CityId, owner: PlayerId, transfer: bool) {
        self.discard_city_sites(city_id);
        // Emergency implements ICityInterface. OnCityDestroyed detaches
        // its rewards on transfer as well as on razing (Windows 55, T263).
        let mut gold = c6_core::BitMask64::EMPTY;
        let mut nuclear = BitMask64::EMPTY;
        self.state.congress.emergency_rewards.retain(|r| {
            if r.source_city != Some(city_id) {
                return true;
            }
            if !r.success && r.key.kind == crate::state::congress::EmergencyKind::CityState {
                gold.insert(r.key.target.index());
            }
            if !r.success && r.key.kind == crate::state::congress::EmergencyKind::Nuclear {
                for member in &r.members {
                    nuclear.insert(member.player.index());
                }
            }
            false
        });
        for player in nuclear.iter_ones() {
            self.state.empire_pressure(PlayerId::from_index(player));
        }
        if gold != c6_core::BitMask64::EMPTY {
            self.state.reprice_routes(|a, b| {
                gold.contains(a.id.index()) && b.kind == crate::state::PlayerKind::CityState
            });
        }
        if let Some(p) = self.state.players.get_mut(owner) {
            let old = p.facts.capital;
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
            let new = p.facts.capital;
            self.state.capital_pressure(owner, old, new);
        }
        // A captured or razed city also loses every visiting ambassador.
        let mut visitors = BitMask64::EMPTY;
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
                visitors.insert(id.index());
                p.unassign_governor(city_id);
                self.state.waypoints.clear();
                self.runtime
                    .changes
                    .diplomacy_changed(&mut self.state.derived, id, owner);
            }
        }
        if visitors != BitMask64::EMPTY {
            self.state.update_envoy_lead(owner);
        }
        for i in visitors.iter_ones() {
            self.influence_changed(PlayerId::from_index(i), owner);
        }
        self.expel_city_spies(city_id);
        self.cancel_city_trade(city_id);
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
        self.disconnect_city_supply(city_id);
        self.preserve_city_religious_sites(city_id);
        self.assign_territory(city_id, new_owner, true);
    }

    // Cities::Destroy removes the sites before freeing the city slot. The
    // departing city still competes for luxuries during that redistribution.
    fn disconnect_city_supply(&mut self, city_id: CityId) {
        let Some(city) = self.state.cities.get(city_id) else {
            return;
        };
        let owner = city.owner;
        for plot in city.territory.clone() {
            self.runtime.changes.supply.0 |= self.state.remove_deposit(plot).0;
        }
        crate::economy::refresh_supply(self, owner);
    }

    fn assign_territory(&mut self, city_id: CityId, new_owner: PlayerId, rebuilding: bool) {
        let (old_owner, plot, territory) = {
            let city = self.state.cities.get_mut(city_id).expect("live city");
            let old = city.owner;
            if old != new_owner {
                city.scottish_enlightenment = [0; 2];
                city.lost_basilikoi_grants = 0;
                city.inherit_religion(self.state.players.get(old).unwrap());
                // Transfer destroys the old trade component. The new
                // owner may receive a post via acquisition effects.
                city.ownership_generation += 1;
                city.trajan_monument = self.state.players.get(new_owner).unwrap().leader
                    == Some(c6_rules::Leader::Trajan)
                    && !city
                        .pillaged_buildings
                        .contains(c6_core::BuildingKind::Monument.index());
                city.initial_monument_culture = city.trajan_monument;
                city.pending_renewables.clear();
                city.city_legacies = Default::default();
                city.erased_building_cards = Default::default();
                city.erased_building_percent.clear();
                city.erased_consulate_faith = 0;
                city.trading_posts = Default::default();
                // Transfer replays SetPillaged with fromCityTransfer, restoring repair credit.
                city.regranted_trade_slots = Default::default();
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
            city.extra_palace_slots = if self.state.players.get(new_owner).unwrap().leader
                == Some(c6_rules::Leader::Mvemba)
            {
                4
            } else {
                0
            };
            (old, city.plot, city.territory.clone())
        };
        if old_owner == new_owner {
            return;
        }
        self.state.redirect_pressure(city_id);
        self.state.update_loyalty_pressure(city_id);
        crate::diplomacy::statements::register_regions(self, new_owner, plot);
        self.state.diplomacy.forget_war_city(city_id);
        self.state.war_sites_changed(city_id);
        for damage in &mut self.state.board.damaged_wonders {
            if self.state.wonders_built[damage.kind.index()] == WonderStatus::Standing(city_id) {
                damage.credited = true;
            }
        }
        self.state.board.set_center_domains(plot);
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
        let buildings = city.buildings;
        let wonders: Vec<_> = territory
            .iter()
            .filter_map(|&plot| self.board().wonder(plot))
            .collect();
        self.transfer_reactor(city_id);
        self.cancel_tribe_targets(city_id);
        self.destroy_city_air_bases(city_id);
        self.end_assignments(city_id, None);
        for &p in &territory {
            let b = &mut self.state.board;
            let before = b.sight_owners(p);
            b.retained_adjacency.retain(|&(plot, _, _)| plot != p);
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
            self.plot_ownership_changed(p, before, after);
            self.extraction_changed(p);
            self.map_changed(p, true);
        }
        self.detach_city(city_id, old_owner, true);
        self.city_membership_changed(old_owner, None, buildings, &wonders);
        self.update_open_air_museums(old_owner, None, Some(plot));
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
        self.state.update_loyalty_pressure(city_id);
        // This city alone changes leader, government, policies and local grants.
        self.state.city_tables(city_id);
        self.city_membership_changed(new_owner, Some(city_id), buildings, &wonders);
        self.update_open_air_museums(new_owner, Some(city_id), Some(plot));
        self.attached_resources(territory);
        self.state.refresh_crossings(plot);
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
        self.disconnect_city_supply(city_id);
        if self.state.operating_wonder_city(WonderKind::TempleArtemis) == Some(city_id)
            && let Some(&plot) = self
                .state
                .cities
                .get(city_id)?
                .territory
                .iter()
                .find(|&&p| self.board().wonder(p) == Some(WonderKind::TempleArtemis))
        {
            self.artemis_amenities(plot, true);
        }
        self.preserve_city_religious_sites(city_id);
        let city = self.state.cities.remove(city_id)?;
        // Recalling traders during detachment can already query loyalty.
        self.state.unlink_city(city_id);
        self.state.diplomacy.forget_war_city(city_id);
        self.state.board.sea_centers.remove(city.plot.index());
        self.remove_reactors(|r| r.city == city_id);
        self.state.parks.retain(|p| p.city != city_id);
        let mut wonders = Vec::new();
        for &p in &city.territory {
            if self.state.board.city_owner[p.index()] == city_id {
                self.plot_ownership_changed(
                    p,
                    self.state.board.sight_owners(p),
                    [PlayerId::NONE; 2],
                );
                self.state.board.owner[p.index()] = PlayerId::NONE;
                self.state.board.clear_improvement(p);
                self.state.board.villages.remove(p.index());

                self.state.board.city_owner[p.index()] = CityId::NONE;
                self.state.border_changed(p, Some(city_id));
                let wonder = self.state.board.wonder[p.index()];
                if wonder.is_some() {
                    wonders.push(wonder);
                    self.state.board.clear_wonder_damage(wonder);
                    self.state.wonders_built[wonder.index()] = WonderStatus::Destroyed;
                    self.state.board.wonder[p.index()] = WonderKind::NONE;
                }
                self.state.refresh_nearby_yields(p);
                self.extraction_changed(p);
                self.map_changed(p, true);
            }
        }
        let owner = self.state.players.get_mut(city.owner).unwrap();
        owner.detach_city_sites(&city);
        for &did in &city.districts {
            self.remove_district(did);
        }
        self.detach_city(city_id, city.owner, false);
        self.city_membership_changed(city.owner, None, city.buildings, &wonders);
        self.update_open_air_museums(city.owner, None, Some(city.plot));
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
            self.clear_congress_holy_majority(city.plot);
        }
        self.state.refresh_crossings(city.plot);
        Some(city)
    }

    // --- Board mutations ---

    pub fn set_fallout(&mut self, plot: PlotId, duration: u32) {
        self.state.fallout.retain(|(p, _)| *p != plot);
        if duration > 0 {
            self.state.fallout.push((plot, self.state.turn + duration));
        }
        // Fallout affects route planning but is absent from both the
        // movement cost map and the remembered plot.
        self.state.update_map_tile(plot);
        self.invalidate_waypoints();
    }

    pub fn fire_silo(&mut self, plot: PlotId) {
        self.state.fired_silos.push(plot);
        self.state.touch_plot(plot);
    }

    pub fn set_route(&mut self, plot: PlotId, tier: RouteTier) {
        let old = self.board().route_tier(plot);
        let rail = self.board().route(plot) == RouteTier::Railroad;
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
        if old == tier && !self.board().is_route_pillaged(plot) {
            return;
        }
        self.state.board.route[plot.index()] = tier;
        self.state.board.route_pillaged.remove(plot.index());
        if rail != (tier == RouteTier::Railroad) {
            self.state.refresh_crossings(plot);
        }
        // Trade prices all non-rail roads alike, including pillaged ones.
        if (old == RouteTier::Railroad) != (tier == RouteTier::Railroad)
            || (!self.board().terrain(plot).is_water()
                && (old == RouteTier::None) != (tier == RouteTier::None))
        {
            self.state.trade_price_changed(plot);
        }
        self.land_use_changed(plot, false);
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
        self.state.refresh_nearby_yields(a);
        self.land_use_changed(a, true);
        if let Some(b) = neighbor {
            self.state.board.river_mask[b.index()] |= dir.opposite().bit();
            self.state.board.refresh_fresh_water(b);
            self.state.refresh_nearby_yields(b);
            self.land_use_changed(b, true);
        }
    }

    pub fn set_cliff(&mut self, a: PlotId, dir: Direction) {
        if let Some(b) = self.state.board.geometry.neighbor(a, dir) {
            self.state.board.cliff_mask[a.index()] |= dir.bit();
            self.state.board.cliff_mask[b.index()] |= dir.opposite().bit();
            self.land_use_changed(b, true);
            self.land_use_changed(a, true);
        }
    }

    pub fn set_continent(&mut self, plot: PlotId, continent: u8) {
        self.state.board.continent[plot.index()] = continent;
        self.state.refresh_nearby_yields(plot);
        self.state.update_map_tile(plot);
        self.invalidate_waypoints();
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
        self.found_city_religion(holy, id);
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
        // Founder grants such as Warrior Monks apply in existing cities
        // even if their local majority never changes.
        self.empire_effects_changed(founder, c6_rules::modifier::CityChange::Religion);
        if let Some(city) = self.state.cities.get(holy) {
            self.remember_moment(
                founder,
                crate::state::MomentKey::ReligionFounded(id, city.plot),
            );
        }
        id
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
            self.alliance_changed(a, b, old.alliance_kind);
        }
    }

    pub(crate) fn end_friendship(&mut self, a: PlayerId, b: PlayerId) {
        let mut changed = false;
        for deal in &mut self.state.diplomacy.deals {
            if deal.active && deal.between(a, b) && deal.terms.friendship {
                deal.terms.friendship = false;
                changed = true;
            }
        }
        if changed {
            self.payment_changed(a, b);
        }
    }

    fn refresh_agreements(&mut self, a: PlayerId, b: PlayerId) {
        let cultural = Some(c6_rules::Alliance::Cultural);
        let before = self.state.diplomacy.get(a, b).alliance_kind == cultural;
        self.state.diplomacy.refresh_agreements(a, b);
        if before != (self.state.diplomacy.get(a, b).alliance_kind == cultural) {
            self.state.pressure_relations(a, b);
        }
    }

    fn payment_changed(&mut self, a: PlayerId, b: PlayerId) {
        self.refresh_agreements(a, b);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
    }

    pub(crate) fn expire_deal_payment(&mut self, index: usize, payer: PlayerId, preceding: usize) {
        let d = &mut self.state.diplomacy.deals[index];
        let payment = if payer == d.from {
            &mut d.terms.give
        } else {
            &mut d.terms.request
        };
        payment.gold_per_turn = 0;
        let expired: Vec<_> = payment.resources.drain(..preceding).collect();
        let (a, b) = (d.from, d.to);
        let other = if payer == a { b } else { a };
        for (kind, n) in expired {
            self.state.delivery(payer, other, kind, -i32::from(n));
        }
        self.payment_changed(a, b);
    }

    pub(crate) fn revoke_deal_open_borders(&mut self, index: usize, payer: PlayerId) {
        let d = &mut self.state.diplomacy.deals[index];
        if payer == d.from {
            d.terms.give.open_borders = false;
        } else {
            d.terms.request.open_borders = false;
        }
        let (a, b) = (d.from, d.to);
        self.payment_changed(a, b);
    }

    pub(crate) fn append_deal_item(
        &mut self,
        index: usize,
        payer: PlayerId,
        kind: Option<crate::state::diplomacy::Exchange>,
        item: crate::diplomacy::assets::Item,
    ) {
        use crate::diplomacy::assets::Item;
        let d = &mut self.state.diplomacy.deals[index];
        assert!(d.active && (payer == d.from || payer == d.to));
        d.terms.exchange_order.extend(kind);
        let payment = if payer == d.from {
            &mut d.terms.give
        } else {
            &mut d.terms.request
        };
        match item {
            Item::Income(n) => payment.gold_per_turn = n,
            Item::Access => payment.open_borders = true,
            Item::Resource(k, n) => payment.resources.push((k, n)),
            _ => unreachable!("instant item is not a recurring payment"),
        }
        let (a, b) = (d.from, d.to);
        if let Item::Resource(k, n) = item {
            self.state
                .delivery(payer, if payer == a { b } else { a }, k, i32::from(n));
        }
        self.payment_changed(a, b);
    }

    pub(crate) fn recheck_deal_visibility(&mut self, a: PlayerId, b: PlayerId) {
        self.state.diplomacy.recheck_visibility(a, b);
        self.state.diplomacy.recheck_visibility(b, a);
    }

    pub fn add_deal(&mut self, deal: crate::state::diplomacy::Deal) {
        let (a, b) = (deal.from, deal.to);
        let active = deal.active;
        let kind = deal.terms.alliance;
        let alliance = kind.is_some();
        if active && (deal.terms.friendship || alliance) {
            self.declaration(a, b, deal.terms.friendship, alliance);
        }
        self.state.deal_deliveries(&deal, 1);
        self.state.diplomacy.deals.push(deal);
        if active {
            let old = self.state.diplomacy.get(a, b);
            self.refresh_agreements(a, b);
            // Agreements::Enact calls SetHasAllied on the recipient.
            // Their outgoing sight triggers first contacts and quests first.
            self.alliance_sight(b, a, old);
            if alliance {
                self.pact_signal(b, a, true);
                self.expel_allied_spies(a, b);
            }
        }
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        if active && alliance {
            self.alliance_changed(a, b, kind);
        }
    }

    pub fn remove_deal(&mut self, index: usize) -> crate::state::diplomacy::Deal {
        let deal = &self.state.diplomacy.deals[index];
        let (a, b) = (deal.from, deal.to);
        let old = self.state.diplomacy.get(a, b);
        let rates = if deal.active
            && deal.terms.alliance == Some(c6_rules::Alliance::Economic)
            && old.alliance_level(self.state.game_speed()) >= 3
        {
            crate::diplomacy::influence::rate_bonuses(self.state())
        } else {
            Vec::new()
        };
        let deal = self.state.diplomacy.deals.remove(index);
        self.state.deal_deliveries(&deal, -1);
        if deal.active {
            self.refresh_agreements(a, b);
            for (minor, kind, prior) in rates {
                crate::diplomacy::influence::retract_lost(self, minor, kind, prior);
            }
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
        if deal.active && deal.terms.alliance.is_some() {
            self.alliance_changed(a, b, deal.terms.alliance);
        }
        deal
    }

    pub fn set_met(&mut self, a: PlayerId, b: PlayerId) {
        if !self.state.diplomacy.has_met(a, b) {
            self.state.diplomacy.set_met(a, b, self.state.turn);
            self.state.pressure_relations(a, b);
            for (major, minor) in [(a, b), (b, a)] {
                self.age_opinion(major, minor);
                crate::diplomacy::agendas::strength::ambiorix(self, major, minor);
                crate::diplomacy::agendas::curtin_liberation(self, major, minor);
                crate::diplomacy::neighbors::contact(self, major, minor);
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
                    self.set_envoys_considered(major, false);
                }
            }
            self.state.waypoints.clear();
            self.runtime
                .changes
                .diplomacy_changed(&mut self.state.derived, a, b);
            self.contact_changed(a, b);
        }
    }

    pub fn set_open_borders(&mut self, host: PlayerId, visitor: PlayerId, open: bool) {
        self.state.diplomacy.set_open_borders(host, visitor, open);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, host, visitor);
    }

    // Each distinct city-center terrain contributes two culture to every
    // Open-Air Museum. The incoming city's own plots are priced separately.
    fn update_open_air_museums(
        &mut self,
        owner: PlayerId,
        incoming: Option<CityId>,
        center: Option<PlotId>,
    ) {
        let board = self.board();
        let others = self
            .state
            .players
            .get(owner)
            .unwrap()
            .cities
            .iter()
            .filter(|&&id| Some(id) != incoming)
            .filter_map(|&id| self.state.cities.get(id));
        if let Some(center) = center
            && others
                .clone()
                .any(|city| board.terrain(city.plot) == board.terrain(center))
        {
            return;
        }
        let museums: Vec<_> = others
            .flat_map(|c| c.territory.iter().copied())
            .filter(|&p| board.improvement(p) == Some(c6_core::ImprovementKind::OpenAirMuseum))
            .collect();
        if !museums.is_empty() {
            self.state
                .plot_income(museums.into_iter(), &[], false, false);
        }
    }

    fn city_membership_changed(
        &mut self,
        id: PlayerId,
        local: Option<CityId>,
        buildings: c6_core::BitMask128,
        wonders: &[WonderKind],
    ) {
        use c6_rules::modifier::CityChange;
        self.state.envoy_thresholds(id);
        self.state.regional_reach(id);
        let Some(p) = self.state.players.get(id) else {
            return;
        };
        let cities = p.cities.clone();
        let capital = p.capital;
        let leader = p.leader;
        // Mvemba can gain or lose a founder's effects with the majority of his cities.
        let majority = p.leader == Some(c6_rules::Leader::Mvemba) && p.religion.is_none();
        self.state.touch_player(id);
        let rules = self.state.rules();
        let buildings = buildings.iter_ones().filter_map(|i| {
            let b = &rules.buildings[i];
            (!b.empire_modifiers.is_empty()
                || b.modifiers
                    .iter()
                    .any(|m| m.target == c6_rules::TargetKind::Player))
            .then_some(CityChange::EmpireBuilding(b.kind))
        });
        let mut empire_plots = majority;
        let mut empire_cities = majority;
        let mut adjacency = false;
        for edit in buildings
            .chain(wonders.iter().copied().map(CityChange::Wonder))
            .chain(majority.then_some(CityChange::Religion))
        {
            for row in rules.modifiers.changed_rows(edit, leader) {
                empire_plots |= row.def.target == c6_rules::TargetKind::Plot
                    || matches!(
                        row.def.channel,
                        c6_rules::Channel::Appeal | c6_rules::Channel::FeatureAppeal
                    );
                adjacency |= row.def.channel == c6_rules::Channel::DistrictAdjacencyFlat;
                empire_cities |= row.def.target == c6_rules::TargetKind::City;
            }
            self.state.player_effects_changed(id, edit);
            self.state.unit_effects_changed(id, edit);
            self.state.city_effects_changed(&cities, edit);
        }
        if majority {
            self.include_movement_classes(id);
        }
        // Only the transferred territory changes its owner. Keep the
        // remaining cities' plots unless an empire grant reaches them.
        if empire_plots {
            self.state.owned_yields(&cities);
        } else {
            if let Some(city) = local {
                self.state.owned_yields(&[city]);
            }
            for city in cities {
                if Some(city) != local && (empire_cities || city == capital) {
                    if adjacency {
                        self.state.district_adjacencies(city);
                    }
                    self.state.reprice_structures(city);
                }
            }
        }
        self.state.player_trade(id);
        if self
            .state
            .players
            .get(id)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
        {
            self.state.refresh_privileges(id);
        }
    }

    // Auckland's production on coast is the only city-state bonus in tile output.
    fn auckland_coast(&mut self, id: PlayerId) {
        for city in self.state.players.get(id).unwrap().cities.clone() {
            let c = self.state.cities.get(city).unwrap();
            let plots: Vec<_> = c
                .territory
                .iter()
                .copied()
                .filter(|&p| self.board().terrain(p) == c6_rules::Terrain::Coast)
                .collect();
            if !plots.is_empty() {
                self.state.tile_output(&plots);
                self.state.refresh_workers(city);
            }
        }
    }

    fn city_state_bonuses(&mut self, id: PlayerId, minor: Option<PlayerId>) {
        if !self.state.board.inland_districts.is_empty()
            && !self
                .state
                .has_city_state_bonus(id, c6_rules::CityState::NanMadol)
        {
            self.state
                .board
                .inland_districts
                .retain(|&(owner, _)| owner != id);
        }
        self.runtime.changes.supply.insert(id.index());
        self.empire_effects_changed(id, c6_rules::modifier::CityChange::Patronage);
        if minor.is_none_or(|m| {
            self.state.players.get(m).and_then(|p| p.city_state)
                == Some(c6_rules::CityState::Auckland)
        }) {
            if !self
                .state
                .has_city_state_bonus(id, c6_rules::CityState::Auckland)
            {
                self.state
                    .board
                    .inland_auckland
                    .retain(|&(owner, _)| owner != id);
            }
            self.auckland_coast(id);
        }
        use c6_rules::CityState::*;
        let bonus = minor.and_then(|m| self.state.players.get(m)?.city_state);
        match bonus {
            None | Some(NanMadol | Vilnius) => self.empire_income(id),
            Some(Geneva | Taruga) => self.state.player_output(id),
            Some(Anshan | Kandy | Johannesburg | Muscat | Singapore | Cardiff) => {
                for city in self.state.players.get(id).unwrap().cities.clone() {
                    match bonus {
                        Some(Anshan | Kandy) => {
                            if !self.state.cities.get(city).unwrap().works.is_empty() {
                                self.state.works_changed(city);
                            }
                        }
                        Some(Cardiff) => self.state.power_changed(city),
                        _ => self.state.city_grants_changed(city),
                    }
                }
            }
            _ => {}
        }
        self.state.player_trade(id);
        self.state.refresh_privileges(id);
        if matches!(bonus, None | Some(MexicoCity)) {
            self.state.regional_reach(id);
        }
    }

    fn patron_bonus(&mut self, patron: PlayerId, minor: PlayerId) {
        self.state.envoy_thresholds(patron);
        self.city_state_bonuses(patron, Some(minor));
        if let Some(ally) = self
            .state
            .ally_at_level(patron, c6_rules::Alliance::Economic, 3)
        {
            self.city_state_bonuses(ally, Some(minor));
        }
    }

    // Amani can change both the envoy thresholds and the copies received
    // through Affluence without changing who holds the lead.
    fn influence_changed(&mut self, sender: PlayerId, minor: PlayerId) {
        visibility::units::update_viewers(self, minor);
        let old = self.state.supplying_patron(minor);
        let new = self.state.suzerain(minor);
        self.state.envoy_thresholds(sender);
        self.runtime.changes.supply.0 |= self.state.supply_recipients(minor).0;
        self.state.refresh_privileges(minor);
        self.runtime.changes.supply.0 |= self.state.supply_recipients(minor).0;
        if old != new {
            let cities = self.state.players.get(minor).unwrap().cities.clone();
            self.state.owned_yields(&cities);
            for city in cities {
                self.state.refresh_city_trade(city);
            }
            for id in old.into_iter().chain(new) {
                self.patron_bonus(id, minor);
            }
        }
    }

    fn contact_changed(&mut self, a: PlayerId, b: PlayerId) {
        for (sender, minor) in [(a, b), (b, a)] {
            if self
                .state
                .players
                .get(minor)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
            {
                let before = self.state.supplying_patron(minor);
                self.influence_changed(sender, minor);
                // A change of patron already updates both players and their economic allies.
                if before == self.state.supplying_patron(minor)
                    && (before == Some(sender)
                        || self
                            .state
                            .ally_at_level(sender, c6_rules::Alliance::Economic, 3)
                            .is_some_and(|a| Some(a) == before))
                {
                    self.city_state_bonuses(sender, Some(minor));
                }
            }
        }
    }

    fn alliance_changed(&mut self, a: PlayerId, b: PlayerId, kind: Option<c6_rules::Alliance>) {
        // Only an economic alliance can share a partner's suzerain bonuses.
        if kind == Some(c6_rules::Alliance::Economic) {
            self.city_state_bonuses(a, None);
            self.city_state_bonuses(b, None);
        } else {
            // Vilnius scales Theater Square adjacency with the strongest
            // alliance of any type, including during a gap between deals.
            for owner in [a, b] {
                self.empire_income(owner);
                self.state.player_trade(owner);
            }
        }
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
                self.change_shared_sight(minor, p, false);
            }
            if let Some(p) = new {
                self.change_shared_sight(minor, p, true);
            }
        }
    }
    /// For influence resolution, which aligns wars and returns a levy
    /// between the outgoing and incoming sight changes.
    pub fn credit_envoys(&mut self, sender: PlayerId, city_state: PlayerId, delta: u16) {
        self.state.diplomacy.add_envoys(sender, city_state, delta);
        self.state.update_envoy_lead(city_state);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, sender, city_state);
        self.influence_changed(sender, city_state);
    }

    pub fn remove_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        let old = self.state.suzerain(city_state);
        self.debit_envoys(sender, city_state, n);
        self.update_patron_sight(city_state, old);
    }
    pub fn debit_envoys(&mut self, sender: PlayerId, city_state: PlayerId, n: u16) {
        self.state.diplomacy.remove_envoys(sender, city_state, n);
        self.state.update_envoy_lead(city_state);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, sender, city_state);
        self.influence_changed(sender, city_state);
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

    pub(crate) fn decay_grievances(&mut self, against: PlayerId, victim: PlayerId, delta: i32) {
        self.state
            .diplomacy
            .decay_grievances(against, victim, delta);
    }

    pub fn add_grievances(&mut self, against: PlayerId, victim: PlayerId, amount: i32) {
        if amount == 0 {
            return;
        }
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

        for id in [a, b] {
            if id.is_some() {
                self.diplomacy.insert(id.index());
                self.supply.insert(id.index());
            }
        }
    }
}

impl WorldMut<'_> {
    fn empire_effects_changed(&mut self, id: PlayerId, edit: c6_rules::modifier::CityChange) {
        self.state.player_effects_changed(id, edit);
        self.state.unit_effects_changed(id, edit);
        if edit == c6_rules::modifier::CityChange::Religion {
            // Missionary Zeal changes terrain entry costs.
            self.include_movement_classes(id);
        }
        let cities = self.state.players.get(id).unwrap().cities.clone();
        self.state.city_effects_changed(&cities, edit);
    }

    fn configure_empire_tables(&mut self, id: PlayerId) {
        if id.is_none() {
            return;
        }
        self.state.player_tables(id);
        self.refresh_unit_effects(id);
        for city in self.state.players.get(id).unwrap().cities.clone() {
            self.state.city_tables(city);
        }
    }

    fn empire_income(&mut self, id: PlayerId) {
        let Some(p) = self.state.players.get(id) else {
            return;
        };
        for city in p.cities.clone() {
            self.state.reprice_structures(city);
        }
    }

    fn refresh_unit_effects(&mut self, id: PlayerId) {
        self.state.refresh_unit_tables(id);
        self.include_movement_classes(id);
    }

    fn include_movement_classes(&mut self, id: PlayerId) {
        if let Some(player) = self.state.players().get(id) {
            for i in 0..player.units.len() {
                let unit = self.state.players().get(id).unwrap().units[i];
                self.state.include_movement_class(unit);
            }
        }
    }
    fn unit_placed(&mut self, id: UnitId, from: Option<PlotId>, to: PlotId, scout: bool) {
        if let Some(p) = from {
            self.state.unlink_unit(id, p);
        }
        if self.unit(id).kind == c6_core::UnitKind::NorwegianBerserker {
            let hostile = self
                .board()
                .owner(to)
                .is_some_and(|owner| self.state.is_at_war(self.unit(id).owner, owner));
            let grants = self.grants(id).unwrap();
            grants.previous_hostile_entry = grants.hostile_entry;
            grants.hostile_entry = hostile;
        }
        self.state.link_unit(id, to);
        self.state.include_movement_class(id);
        if !self.runtime.is_live() {
            return;
        }

        let u = *self.unit(id);
        crate::engine::arrivals::arrive(self, Some((id, u.owner)), from, to);
        visibility::units::unit(self, u, true, scout);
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
        visibility::units::unit(self, u, false, false);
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
        let enabled = || visibility::alliance_trait(self.state(), donor, viewer);
        let added = after.resolve(enabled);
        if added != before.resolve(enabled) {
            visibility::units::share(self, donor, viewer, added, blocker);
        }
    }
    fn refresh_sight(&mut self, owner: PlayerId) {
        if self.runtime.is_live() {
            let mask = visibility::recipients(self.state(), BitMask64::bit(owner.index()));
            visibility::refresh_changed(self, mask, BitMask64::EMPTY);
        }
    }
}
