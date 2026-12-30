//! Strictly read-only fog-of-war projection (`PlayerView`) and legal action
//! enumeration (`ActionSpace`).
//!
//! Architectural invariant: zero interior mutability (`OnceLock`, `AtomicBool`,
//! `RefCell`), zero engine signaling backdoors.

pub mod climate;
mod congress;
pub use congress::CongressResult;
mod deals;
mod deployment;
pub use deployment::DeploymentRegion;
mod espionage;
pub use espionage::{SpyCityActivity, SpyDestination, SpyDistrictActivity};
mod intelligence;
pub use intelligence::{
    CityIntelligence, GovernorIntelligence, ObservedProduction, ProductionType,
};
mod levy;
mod names;
mod production;
mod religion;
mod research;
pub use production::ProductionForecast;
mod trade;
mod turn;
mod workers;
mod works;
pub use deals::{DealAssets, OpinionModifier};
pub use turn::{ReadyUnit, TurnReview};

use c6_core::{
    CityId, CivicKind, EntityId, GovernmentKind, ImprovementKind, PlayerId, PlotId, PolicyKind,
    PromotionKind, TechKind, UnitId, Yields,
};
use c6_rules::{AttackMode, CompiledRules, GovernorKind, StockIds};
use c6_sim::state::{City, Player, PlayerKind, ProductionItem, RememberedPlot, Unit};
use c6_sim::{
    Obligation, Simulator,
    combat::{self, CombatForecast},
    diplomacy, economy, lifecycle, movement, progression,
};

/// Read-only view of the world from a single player's fog-of-war perspective.
pub struct PlayerView<'a> {
    simulator: Option<&'a Simulator>,
    world: c6_sim::World<'a>,
    stock_ids: StockIds,
    actor: PlayerId,
    player: &'a Player,
}

#[derive(Clone, Copy, Debug)]
pub struct VisibleUnit {
    pub formation: c6_rules::MilitaryFormation,
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: c6_core::UnitKind,
    pub plot: PlotId,
    pub hp: i16,
}

#[derive(Clone, Copy, Debug)]
pub struct VisibleCity {
    pub id: CityId,
    pub owner: PlayerId,
    pub plot: PlotId,
    pub hp: i16,
    pub max_hp: i16,
    pub outer_hp: i16,
    pub population: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct AttackOption {
    pub target: combat::CombatTarget,
    pub target_hp: i16,
    pub mode: AttackMode,
    pub target_plot: PlotId,
    pub forecast: CombatForecast,
}

impl<'a> PlayerView<'a> {
    /// Only NPC views can preview synchronized choices. A major policy
    /// must not be able to inspect future game rolls.
    pub fn preview_decision(
        &self,
        choose: impl FnOnce(&mut c6_sim::DecisionDraws) -> c6_sim::Command,
    ) -> Option<c6_sim::Decision> {
        (self.player.kind != PlayerKind::Major)
            .then(|| c6_sim::Decision::preview(self.world.state(), self.actor, choose))
    }
    pub fn from_simulator(sim: &'a Simulator, actor: PlayerId) -> Option<Self> {
        let mut view = Self::new(sim.world(), sim.stock_ids(), actor)?;
        view.simulator = Some(sim);
        Some(view)
    }

    pub fn new(world: c6_sim::World<'a>, stock_ids: StockIds, actor: PlayerId) -> Option<Self> {
        let player = world.state().players().get(actor)?;
        Some(Self {
            simulator: None,
            world,
            stock_ids,
            actor,
            player,
        })
    }

    #[inline]
    pub fn rules(&self) -> &'a CompiledRules {
        self.world.rules()
    }

    #[inline]
    pub fn stock_ids(&self) -> StockIds {
        self.stock_ids
    }

    #[inline]
    pub fn actor(&self) -> PlayerId {
        self.actor
    }

    #[inline]
    pub fn player(&self) -> &'a Player {
        self.player
    }

    /// Maximum unreserved amount of each strategic resource kept at turn end.
    pub fn stockpile_capacity(&self) -> i32 {
        economy::stockpile::capacity(self.rules(), self.world.state(), self.player)
    }

    /// Spendable amount before the display and trade caps, excluding reserved stock.
    pub fn available_strategic_resource(&self, resource: c6_core::ResourceKind) -> i32 {
        economy::stockpile::available(self.player, resource)
    }

    /// Score used by the victory comparison, frozen at this seat's activation.
    pub fn victory_score(&self) -> i32 {
        lifecycle::victory_score(self.rules(), self.world.state(), self.actor)
    }

    /// Current line items, including changes since this seat's activation.
    pub fn live_score(&self) -> lifecycle::ScoreBreakdown {
        lifecycle::live_score(self.rules(), self.world.state(), self.actor)
    }

    #[inline]
    pub fn game_speed(&self) -> c6_rules::GameSpeed {
        self.world.state().game_speed()
    }
    pub fn world_era(&self) -> c6_rules::Era {
        self.world.state().world_era()
    }
    /// The announced world-era transition, locked for the entire countdown.
    pub fn era_transition_turn(&self) -> Option<u32> {
        self.world.state().era_transition_turn()
    }
    /// Our first rail connection, including the names at construction time.
    pub fn first_railroad(&self) -> Option<&'a c6_sim::state::game::RailroadConnection> {
        self.world.state().first_railroad(self.actor)
    }
    /// First enactment of each government tier in chronological order.
    pub fn government_moments(
        &self,
    ) -> impl Iterator<Item = &'a c6_sim::state::game::GovernmentMoment> {
        self.world.state().government_moments(self.actor)
    }
    /// Our first units by strategic resource, domain and formation rank.
    pub fn unit_moments(&self) -> impl Iterator<Item = &'a c6_sim::state::game::UnitMoment> {
        self.world.state().unit_moments(self.actor)
    }
    /// Our Great People at the time of recruitment, including retired individuals.
    pub fn recruitment_moments(
        &self,
    ) -> impl Iterator<Item = &'a c6_sim::state::great_people::RecruitmentMoment> {
        self.world
            .state()
            .great_people()
            .recruitment_moments(self.actor)
    }
    pub fn era_thresholds(&self) -> (u32, u32) {
        progression::ages::thresholds_at_speed(self.player, self.game_speed())
    }
    /// Military, economic, diplomatic and wildcard capacities, including active modifiers.
    pub fn policy_slots(&self) -> [u8; 4] {
        progression::government::policy_slots(self.rules(), self.world.state(), self.player)
    }

    /// Current occupied positions, including cards placed in wildcard slots.
    pub fn policy_placements(&self) -> Vec<c6_sim::state::PolicyPlacement> {
        progression::government::placements(self.rules(), self.world.state(), self.player)
    }

    pub fn anarchy_turns(&self, gov: GovernmentKind) -> u32 {
        progression::government::anarchy_turns(self.player, gov)
    }

    pub fn policy_unlock_cost(&self) -> i64 {
        progression::policy_unlock_cost(self.rules(), self.world.state(), self.actor)
    }
    pub fn turn(&self) -> u32 {
        self.world.state().turn()
    }

    pub fn calendar_month(&self) -> i32 {
        self.world.state().calendar_month()
    }

    pub fn calendar_year(&self) -> i32 {
        self.world.state().calendar_year()
    }

    pub fn natural_wonder(&self, plot: PlotId) -> Option<c6_core::NaturalWonderKind> {
        self.is_discovered(plot)
            .then(|| self.world.state().board().natural_wonder(plot))
            .flatten()
    }

    pub fn route_damage(&self, plot: PlotId) -> Option<c6_core::RouteTier> {
        let b = self.world.state().board();
        (self.is_visible(plot) && b.is_route_pillaged(plot)).then(|| b.route_tier(plot))
    }

    #[inline]
    pub fn map_width(&self) -> u16 {
        self.world.state().board().geometry().width()
    }

    #[inline]
    pub fn wraps_x(&self) -> bool {
        self.world.state().board().geometry().wrap_x()
    }

    #[inline]
    pub fn map_height(&self) -> u16 {
        self.world.state().board().geometry().height()
    }

    #[inline]
    pub fn plot_count(&self) -> usize {
        self.world.state().board().plot_count()
    }

    #[inline]
    pub fn distance(&self, a: PlotId, b: PlotId) -> u32 {
        self.world.state().board().geometry().distance(a, b)
    }

    #[inline]
    pub fn neighbors(&self, plot: PlotId) -> [PlotId; 6] {
        self.world.state().board().geometry().neighbors_raw(plot)
    }

    #[inline]
    pub fn is_visible(&self, plot: PlotId) -> bool {
        self.player.visible.contains(plot.index())
    }

    #[inline]
    pub fn is_discovered(&self, plot: PlotId) -> bool {
        self.player.discovered.contains(plot.index())
    }

    /// Remembered plot snapshot if discovered, `None` if still shrouded in fog.
    #[inline]
    pub fn remembered_plot(&self, plot: PlotId) -> Option<RememberedPlot> {
        if self.is_discovered(plot) {
            Some(self.player.remembered[plot.index()])
        } else {
            None
        }
    }

    #[inline]
    pub fn own_tribe(&self, id: c6_core::TribeId) -> Option<&'a c6_sim::state::Tribe> {
        if self.player.kind != PlayerKind::Barbarian {
            return None;
        }
        self.world.state().tribes().get(id.index())
    }

    #[inline]
    fn own_camp_records(&self) -> &'a [c6_sim::state::BarbarianCamp] {
        if self.player.kind == PlayerKind::Barbarian {
            self.world.state().camps()
        } else {
            &[]
        }
    }

    #[inline]
    pub fn own_tribes(
        &self,
    ) -> impl DoubleEndedIterator<Item = (c6_core::TribeId, &'a c6_sim::state::Tribe)> + '_ {
        // The outpost list excludes dispersed tribes whose existing
        // operations still own units. Keep their original tribe IDs.
        let tribes = if self.player.kind == PlayerKind::Barbarian {
            self.world.state().tribes()
        } else {
            &[]
        };
        tribes
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.alive || t.report.is_some() || t.muster.is_some() || t.expedition.is_some()
            })
            .map(|(i, t)| (c6_core::TribeId::from_index(i), t))
    }

    pub fn expedition_at_objective(&self, id: c6_core::TribeId) -> bool {
        c6_sim::world::expedition_at_objective(self.rules(), self.world.state(), self.actor, id)
    }

    pub fn tribe_rallied(&self, id: c6_core::TribeId) -> bool {
        c6_sim::world::tribe_rallied(self.rules(), self.world.state(), self.actor, id)
    }

    /// Ordered membership is stable when a different escort's removal
    /// renumbers this group in the arena.
    pub fn own_group(&self, id: UnitId) -> Option<c6_sim::state::world_mut::escorts::EscortGroup> {
        self.own_unit(id)?;
        Some(self.world.state().escort_group(id))
    }

    pub fn own_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.world
            .state()
            .units()
            .get(id)
            .filter(|u| u.owner == self.actor)
    }

    /// Return the first legal friendly swap in arrival order on one tile.
    pub fn swap_partner_at(&self, unit: UnitId, to: PlotId) -> Option<UnitId> {
        if to.index() >= self.plot_count() || self.own_unit(unit).is_none() {
            return None;
        }
        self.world
            .runtime()
            .units_at(to)
            .find(|&other| self.can_swap_units(unit, other))
    }

    /// Base terrain and ice come from memory. Natural wonder locations
    /// and their passability are permanent once discovered.
    pub fn known_passable(&self, plot: PlotId) -> bool {
        plot.index() < self.plot_count()
            && self.remembered_plot(plot).is_some_and(|m| {
                m.terrain != c6_rules::Terrain::Mountain
                    && m.feature != c6_rules::Feature::Ice
                    && !self
                        .world
                        .state()
                        .board()
                        .landmark(plot)
                        .is_some_and(|l| l.impassable)
            })
    }

    /// Only the two currently owned participants may identify a
    /// barbarian capture order. No foreign positions are disclosed.
    pub fn own_barbarian_captures(
        &self,
    ) -> impl Iterator<Item = c6_sim::state::game::BarbarianCapture> + '_ {
        self.world
            .state()
            .barbarian_captures()
            .iter()
            .copied()
            .filter(|c| {
                self.player.kind == PlayerKind::Barbarian
                    && self.own_unit(c.civilian).is_some()
                    && self.own_unit(c.captor).is_some()
            })
    }

    pub fn own_camps(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.own_camp_records().iter().map(|camp| camp.plot)
    }

    #[inline]
    pub fn is_visible_camp(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.world.state().board().has_camp(plot)
    }

    /// Includes new camp notices and last sightings. Dispersal outside
    /// the player's sight leaves this memory intact until another observation.
    pub fn is_known_camp(&self, plot: PlotId) -> bool {
        if self.is_visible(plot) {
            self.is_visible_camp(plot)
        } else {
            self.remembered_plot(plot)
                .is_some_and(RememberedPlot::has_camp)
        }
    }

    #[inline]
    pub fn is_visible_goody(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.world.state().board().has_goody(plot)
    }

    pub fn is_visible_meteor(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.world.state().board().has_meteor(plot)
    }

    pub fn is_visible_village(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.world.state().board().has_village(plot)
    }

    #[inline]
    pub fn fallout(&self, plot: PlotId) -> Option<u32> {
        self.is_visible(plot)
            .then(|| self.world.state().fallout(plot))
    }

    pub fn flight(&self, unit: UnitId) -> Option<&'a c6_sim::state::air::Flight> {
        self.world
            .state()
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor)?;
        self.world.state().flight(unit)
    }

    pub fn can_order_aircraft(&self, order: combat::air::Order) -> bool {
        self.forecast_air_order(order).is_some()
    }

    pub fn iter_park_sites(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.owned_cities()
            .flat_map(|(_, c)| c.territory.iter().copied())
            .filter(move |&north| {
                progression::parks::prepare(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    unit,
                    north,
                )
                .is_some()
            })
    }

    pub fn domestic_tourists(&self) -> i64 {
        progression::culture::domestic_tourists(self.world.state(), self.actor)
    }

    /// Last distribution on this player's own lifetime tourism map.
    pub fn tourists_at(&self, plot: PlotId) -> i32 {
        self.player
            .tourism
            .locations
            .iter()
            .find(|l| l.plot == plot)
            .map_or(0, |l| l.visitors)
    }

    pub fn visiting_tourists(&self) -> i64 {
        progression::culture::visiting_tourists(self.world.state(), self.actor)
    }

    pub fn culturally_dominant_over(&self, target: PlayerId) -> bool {
        self.player.tourism.dominant_over.contains(target.index())
    }

    /// Last activation's estimate. A tie preserves the prior estimate.
    pub fn turns_until_dominant(&self, target: PlayerId) -> Option<u32> {
        let p = self.world.state().players().get(target)?;
        if !p.alive
            || p.kind != c6_sim::state::PlayerKind::Major
            || self.world.state().same_team(self.actor, target)
            || !self.world.state().diplomacy().has_met(self.actor, target)
        {
            return None;
        }
        self.player
            .tourism
            .from
            .get(target.index())?
            .turns_until_dominant
    }

    /// Slowest rival estimate. Unknown if any opposing major lacks one.
    pub fn turns_until_culture_victory(&self) -> Option<u32> {
        progression::culture::turns_until_culture_victory(self.world.state(), self.actor)
    }

    /// Revealed eligible venues, independent of movement remaining.
    pub fn iter_concert_sites(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        progression::concerts::activation_plots(self.rules(), self.world.state(), self.actor, unit)
    }

    /// Revealed eligible venues in the band's neighborhood, in ring order.
    pub fn iter_concert_sites_in_range(
        &self,
        unit: UnitId,
        range: u16,
    ) -> impl Iterator<Item = PlotId> + '_ {
        progression::concerts::nearby_activation_plots(
            self.rules(),
            self.world.state(),
            self.actor,
            unit,
            range,
        )
    }

    /// Evaluate a revealed destination with current promotions, sales and host diplomacy.
    pub fn concert_at(&self, unit: UnitId, plot: PlotId) -> Option<progression::concerts::Concert> {
        progression::concerts::preview(self.rules(), self.world.state(), self.actor, unit, plot)
    }

    /// Destination requirements and tooltip, independent of remaining movement.
    pub fn concert_status_at(
        &self,
        unit: UnitId,
        plot: PlotId,
    ) -> Option<progression::concerts::ConcertStatus> {
        progression::concerts::status_at(self.rules(), self.world.state(), self.actor, unit, plot)
    }

    /// XP2 excludes the operation entirely after movement ends.
    pub fn concert_status(&self, unit: UnitId) -> Option<progression::concerts::ConcertStatus> {
        let u = self.world.state().units().get(unit)?;
        if u.movement.is_zero() {
            return None;
        }
        self.concert_status_at(unit, u.plot)
    }

    /// The concert the band can perform now, on its current plot.
    pub fn concert(&self, unit: UnitId) -> Option<progression::concerts::Concert> {
        progression::concerts::prepare(self.rules(), self.world.state(), self.actor, unit)
    }

    pub fn founded_religions(&self) -> impl Iterator<Item = c6_core::ReligionId> + '_ {
        self.world.state().religions().iter().map(|(id, _)| id)
    }

    /// XP2 culture meter estimate using the current unboosted city rate.
    pub fn border_turns(&self, city: CityId) -> Option<u32> {
        self.world
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        c6_sim::economy::border_turns(self.rules(), self.world.state(), city)
    }

    /// Visible choices offered by this city, before checking the treasury.
    pub fn purchasable_plots(&self, city: CityId) -> impl Iterator<Item = PlotId> + '_ {
        c6_sim::economy::purchasable_plots(self.rules(), self.world.state(), self.actor, city)
            .filter(|&plot| self.is_visible(plot))
    }

    /// Quote in hundredths of gold for an observed plot next to our territory.
    pub fn plot_purchase_cost(&self, city: CityId, plot: PlotId) -> Option<i64> {
        if plot.index() >= self.plot_count() || !self.is_visible(plot) {
            return None;
        }
        c6_sim::economy::plot_purchase_cost(
            self.rules(),
            self.world.state(),
            self.actor,
            city,
            plot,
        )
    }

    /// Our influence including established governor bonuses in a known City-State.
    pub fn effective_envoys(&self, minor: PlayerId) -> Option<i32> {
        let p = self.world.state().players().get(minor)?;
        (p.alive && p.kind == PlayerKind::CityState && self.has_met(minor))
            .then(|| self.world.state().effective_envoys(self.actor, minor))
    }

    /// Includes shared bonuses from a level-three economic alliance.
    pub fn receives_suzerain_bonus(&self, minor: PlayerId) -> Option<bool> {
        self.effective_envoys(minor)?;
        Some(
            self.world
                .state()
                .receives_suzerain_bonus(self.actor, minor),
        )
    }

    pub fn relation(&self, other: PlayerId) -> Option<c6_sim::state::Relation> {
        self.has_met(other)
            .then(|| self.world.state().diplomacy().get(self.actor, other))
    }

    pub fn diplomatic_visibility(&self, other: PlayerId) -> Option<u8> {
        self.diplomatic_sources(other)
            .map(|sources| sources.level())
    }

    /// Declarations involving this seat, including inherited wars.
    /// Permanent hostility and first contact do not count as declarations.
    pub fn war_starts(&self) -> u32 {
        self.world.state().diplomacy().war_starts(self.actor)
    }

    pub fn is_at_war(&self, other: PlayerId) -> bool {
        self.world.state().is_at_war(self.actor, other)
    }

    #[inline]
    pub fn has_met(&self, other: PlayerId) -> bool {
        self.world.state().diplomacy().has_met(self.actor, other)
    }

    /// City-state identity is available after first contact.
    pub fn city_state(&self, other: PlayerId) -> Option<c6_rules::CityState> {
        let p = self.world.state().players().get(other)?;
        (p.kind == PlayerKind::CityState && (other == self.actor || self.has_met(other)))
            .then_some(p.city_state)
            .flatten()
    }

    pub fn city_state_quest(&self, minor: PlayerId) -> Option<c6_sim::state::quests::Quest> {
        self.has_met(minor)
            .then(|| self.world.state().quest(self.actor, minor))
            .flatten()
    }

    pub fn known_players(&self) -> Vec<(PlayerId, PlayerKind, bool)> {
        self.iter_known_players().collect()
    }

    pub fn iter_known_players(&self) -> impl Iterator<Item = (PlayerId, PlayerKind, bool)> + '_ {
        self.world
            .state()
            .players()
            .iter()
            .filter(|&(id, p)| {
                id != self.actor
                    && p.alive
                    && self.world.state().diplomacy().has_met(self.actor, id)
            })
            .map(|(id, p)| (id, p.kind, self.world.state().is_at_war(self.actor, id)))
    }

    pub fn owned_units(&self) -> impl Iterator<Item = (UnitId, &'a Unit)> + '_ {
        self.player
            .units
            .iter()
            .filter_map(|&uid| self.world.state().units().get(uid).map(|u| (uid, u)))
    }

    pub fn own_city(&self, id: CityId) -> Option<&'a City> {
        self.world
            .state()
            .cities()
            .get(id)
            .filter(|city| city.owner == self.actor)
    }

    pub fn owned_cities(&self) -> impl Iterator<Item = (CityId, &'a City)> + '_ {
        self.player
            .cities
            .iter()
            .filter_map(|&cid| self.world.state().cities().get(cid).map(|c| (cid, c)))
    }

    /// All currently visible foreign units (strictly fog-redacted).
    pub fn visible_foreign_units(&self) -> Vec<VisibleUnit> {
        self.iter_visible_foreign_units().collect()
    }

    pub fn iter_visible_foreign_units(&self) -> impl Iterator<Item = VisibleUnit> + '_ {
        c6_sim::visibility::observed_units(self.world, self.player).filter_map(|(u, plot)| {
            (u.owner != self.actor).then_some(VisibleUnit {
                formation: u.formation,
                id: u.id,
                owner: u.owner,
                kind: u.kind,
                plot,
                hp: u.hp,
            })
        })
    }

    /// All currently visible foreign cities (strictly fog-redacted).
    pub fn visible_foreign_cities(&self) -> Vec<VisibleCity> {
        self.iter_visible_foreign_cities().collect()
    }

    pub fn iter_visible_foreign_cities(&self) -> impl Iterator<Item = VisibleCity> + '_ {
        self.world
            .state()
            .cities()
            .iter()
            .filter(|(_, c)| c.owner != self.actor && self.is_visible(c.plot))
            .map(|(id, c)| VisibleCity {
                id,
                owner: c.owner,
                plot: c.plot,
                hp: c.hp,
                max_hp: c.max_hp,
                outer_hp: c.outer_hp,
                population: c.population,
            })
    }

    /// Owning city is live intelligence only on currently visible plots.
    pub fn visible_owning_city(&self, plot: PlotId) -> Option<CityId> {
        self.is_visible(plot)
            .then(|| self.world.state().board().city_owner(plot))
            .flatten()
    }

    pub fn city_yields(&self, city: CityId) -> Yields {
        if self
            .world
            .state()
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == self.actor)
        {
            economy::city_yields(self.rules(), self.world.state(), city)
        } else {
            Yields::ZERO
        }
    }

    pub fn pending_capture(&self) -> Option<CityId> {
        self.world
            .state()
            .pending_capture()
            .filter(|_| self.world.state().active_player() == self.actor)
            .map(|capture| capture.city)
    }

    pub fn legal_dispositions(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = c6_sim::CaptureDisposition> + '_ {
        use c6_sim::CaptureDisposition::*;
        [Keep, Raze, Liberate, LiberatePrevious, Reject]
            .into_iter()
            .filter(move |&choice| {
                lifecycle::ownership::validate_disposition(
                    self.world.state(),
                    self.actor,
                    city,
                    choice,
                )
                .is_ok()
            })
    }

    /// Whole light-years required to win at the current speed.
    pub fn expedition_target(&self) -> u16 {
        c6_rules::SpaceProject::distance(self.world.state().game_speed())
    }
    /// Current expedition travel in light-years per activation.
    pub fn expedition_speed(&self) -> u16 {
        progression::space::speed(self.rules(), self.world.state(), self.actor)
    }

    /// Own Great Person balances, credited earnings and current recurring rates.
    pub fn great_person_points(
        &self,
    ) -> impl Iterator<Item = progression::great_people::PointAccount> + '_ {
        progression::great_people::point_accounts(self.rules(), self.world.state(), self.actor)
    }

    /// All public offers, with this player's recruitment, pass and patronage terms.
    pub fn great_people(&self) -> impl Iterator<Item = progression::great_people::Choice> + '_ {
        progression::great_people::choices(self.rules(), self.world.state(), self.actor)
    }

    pub fn can_activate_great_person(&self, unit: UnitId) -> bool {
        progression::great_people::actions::prepare(self.stock_ids, self.world, self.actor, unit)
            .is_some()
    }
    pub fn can_choose_great_person(&self, order: progression::great_people::Order) -> bool {
        progression::great_people::validate(self.rules(), self.world.state(), self.actor, order)
            .is_ok()
    }

    pub fn available_dedications(&self) -> impl Iterator<Item = c6_rules::Dedication> + '_ {
        progression::ages::available(self.player, self.world.state().world_era())
    }

    pub fn obligations(&self) -> Vec<Obligation> {
        self.iter_obligations().collect()
    }

    pub fn iter_obligations(&self) -> impl Iterator<Item = Obligation> + '_ {
        c6_sim::engine::iter_obligations(self.rules(), self.world.state(), self.actor)
    }

    pub fn available_governments(&self) -> Vec<GovernmentKind> {
        self.rules()
            .governments
            .iter()
            .filter(|g| {
                progression::can_adopt_government(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    g.kind,
                )
                .is_ok()
            })
            .map(|g| g.kind)
            .collect()
    }

    pub fn available_policies(&self) -> Vec<PolicyKind> {
        self.rules()
            .policies
            .iter()
            .filter(|pol| {
                progression::government::eligible(
                    self.rules(),
                    self.world.state(),
                    self.player,
                    pol,
                )
            })
            .map(|pol| pol.kind)
            .collect()
    }

    /// Hypothetical site based on remembered terrain and known city centers.
    pub fn observed_found_site(&self, plot: PlotId) -> bool {
        lifecycle::observed_found_site(self.rules(), self.world.state(), self.actor, plot)
    }
    pub fn can_found_city(&self, settler: UnitId) -> bool {
        lifecycle::can_found_city(self.rules(), self.world.state(), self.actor, settler).is_ok()
    }

    pub fn legal_improvements(&self, builder: UnitId) -> Vec<ImprovementKind> {
        self.rules()
            .improvements
            .iter()
            .filter(|imp| {
                economy::can_build_improvement(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    builder,
                    imp.kind,
                )
                .is_ok()
            })
            .map(|imp| imp.kind)
            .collect()
    }

    /// Advertised field units in notification order, target first. A
    /// pending operation or spent movement may still prevent promotion.
    pub fn promotion_notice(&self) -> impl Iterator<Item = UnitId> + '_ {
        self.world.state().promotion_notice(self.actor)
    }

    pub fn legal_promotions(&self, unit: UnitId) -> Vec<PromotionKind> {
        self.iter_legal_promotions(unit).collect()
    }

    pub fn iter_legal_promotions(&self, unit: UnitId) -> impl Iterator<Item = PromotionKind> + '_ {
        self.promotion_options(unit, false)
    }

    /// Choices a unit can issue directly or immediately after Cancel.
    pub fn iter_tactical_promotions(
        &self,
        unit: UnitId,
    ) -> impl Iterator<Item = PromotionKind> + '_ {
        self.promotion_options(unit, true)
    }

    fn promotion_options(
        &self,
        unit: UnitId,
        cancel: bool,
    ) -> impl Iterator<Item = PromotionKind> + '_ {
        self.own_unit(unit)
            .filter(|u| {
                u.can_promote()
                    && !u.movement.is_zero()
                    && (!u.has_pending_operation() || cancel && self.can_cancel(unit))
            })
            .into_iter()
            .flat_map(move |u| {
                self.rules()
                    .promotions
                    .iter()
                    .filter(move |p| progression::can_promote_when_clear(self.rules(), u, p.kind))
                    .map(|p| p.kind)
            })
    }

    pub fn can_send_envoy(&self, city_state: PlayerId) -> bool {
        diplomacy::can_send_envoy(self.world.state(), self.actor, city_state).is_ok()
    }

    pub fn gold_purchase_cost(&self, city: CityId, item: ProductionItem) -> Option<i64> {
        economy::Currency::Gold
            .quote(self.rules(), self.world.state(), self.actor, city, item)
            .ok()
    }

    pub fn can_upgrade_unit(&self, unit: UnitId) -> bool {
        self.upgrade_quote(unit).is_some()
    }

    /// AI Targets only includes active Traders. An idle Trader can still
    /// be plundered explicitly when a military unit shares its tile.
    pub fn visible_occupation_target(&self, id: UnitId) -> Option<combat::occupation::Action> {
        use combat::occupation::Action;
        let target = self.world.state().units().get(id)?;
        let action = if self.rules().unit(target.kind).flags.is_trader {
            if !economy::trade::is_active_trader(self.world.state(), id) {
                return None;
            }
            Action::Plunder
        } else {
            Action::Condemn
        };
        action
            .observed(self.rules(), self.world.state(), self.actor, target)
            .then_some(action)
    }

    pub fn can_condemn_heretic(&self, unit: UnitId) -> bool {
        combat::occupation::Action::Condemn
            .validate(self.world, self.actor, unit)
            .is_ok()
    }

    pub fn can_plunder_trade_route(&self, unit: UnitId) -> bool {
        combat::occupation::Action::Plunder
            .validate(self.world, self.actor, unit)
            .is_ok()
    }

    /// Revealed dig destinations in plot order, or center and successive
    /// rings for a bounded search. This does not check travel time.
    pub fn iter_excavation_targets(
        &self,
        unit: UnitId,
        range: Option<u16>,
    ) -> impl Iterator<Item = PlotId> + '_ {
        progression::archaeology::activation_plots(
            self.rules(),
            self.world.state(),
            self.actor,
            unit,
            range,
        )
    }

    pub fn can_extract_artifact(&self, unit: UnitId) -> bool {
        c6_sim::progression::archaeology::extractable(
            self.rules(),
            self.world.state(),
            self.actor,
            unit,
        )
        .is_some()
    }
    /// The next attribution prompt, including the find's location, both
    /// historical eras and the archaeologist's home collection.
    pub fn pending_artifact(&self) -> Option<c6_sim::state::archaeology::Assignment> {
        c6_sim::progression::archaeology::pending(self.world.state(), self.actor)
    }

    pub fn artifact_player_choices(&self) -> impl Iterator<Item = PlayerId> + '_ {
        c6_sim::progression::archaeology::choices(self.world.state(), self.actor)
    }
    pub fn archaeologist_home(&self, unit: UnitId) -> Option<CityId> {
        self.world
            .state()
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor)?;
        Some(self.world.state().archaeology().assignment(unit)?.city)
    }
    pub fn iter_coastal_raid_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        economy::coastal_raid::targets(self.world, self.actor, unit)
    }

    pub fn can_pillage(&self, unit: UnitId) -> bool {
        economy::actions::prepare_pillage(self.rules(), self.world.state(), self.actor, unit)
            .is_ok()
    }

    pub fn iter_transfer_destinations(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        movement::transfer::destinations(self.world, self.actor, unit)
    }

    pub fn legal_trade_destinations(&self, trader: UnitId) -> Vec<CityId> {
        economy::trade::legal_destinations(self.rules(), self.world.state(), self.actor, trader)
            .into_iter()
            .filter(|&id| {
                self.player.kind == PlayerKind::Major
                    || self.world.state().cities().get(id).is_some_and(|c| {
                        (c.owner == self.actor || self.is_visible(c.plot))
                            && self.idle_trader_origin(trader).is_some_and(|origin| {
                                economy::trade::observed_path(
                                    self.rules(),
                                    self.world.state(),
                                    origin,
                                    id,
                                    &[],
                                )
                            })
                    })
            })
            .collect()
    }

    pub fn can_appoint_governor(&self, governor: GovernorKind) -> bool {
        self.player.can_appoint_governor(governor)
    }

    pub fn can_promote_governor(&self, promotion: c6_rules::GovernorPromotion) -> bool {
        self.player.can_promote_governor(promotion)
    }

    /// Owner turns until effects apply at the current post or after a
    /// legal assignment. Zero means immediate establishment on return.
    pub fn governor_turns_remaining(&self, governor: GovernorKind, city: CityId) -> Option<u8> {
        (self.player.governor_at(city) == Some(governor)
            || self.can_assign_governor(governor, city))
        .then(|| self.player.governor_turns_remaining(governor, city))
    }

    pub fn can_assign_governor(&self, governor: GovernorKind, city: CityId) -> bool {
        diplomacy::loyalty::can_assign_governor(self.world.state(), self.actor, governor, city)
            .is_ok()
    }
}

mod settled;
pub use settled::ReconPriority;
mod air_combat;
mod airlift;
mod clans;
mod tactics;
pub use tactics::VisibleThreat;
