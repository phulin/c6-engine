//! Strictly read-only fog-of-war projection (`PlayerView`) and legal action
//! enumeration (`ActionSpace`).
//!
//! Architectural invariant: zero interior mutability (`OnceLock`, `AtomicBool`,
//! `RefCell`), zero engine signaling backdoors.

use c6_core::{
    BeliefId, CityId, CivicKind, EntityId, GovernmentKind, ImprovementKind, PlayerId, PlotId,
    PolicyKind, PromotionKind, TechKind, UnitId, Yields,
};
use c6_rules::{AttackMode, BeliefKind, CompiledRules, GovernorKind, StockIds};
use c6_sim::{
    Obligation, SimRuntime, Simulator,
    combat::{self, CombatForecast},
    diplomacy, economy, lifecycle, movement, progression,
};
use c6_state::{City, GameState, Player, PlayerKind, ProductionItem, RememberedPlot, Unit};

/// Read-only view of the world from a single player's fog-of-war perspective.
pub struct PlayerView<'a> {
    rules: &'a CompiledRules,
    stock_ids: StockIds,
    state: &'a GameState,
    runtime: &'a SimRuntime,
    actor: PlayerId,
    player: &'a Player,
}

#[derive(Clone, Copy, Debug)]
pub struct VisibleUnit {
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
    pub fn from_simulator(sim: &'a Simulator, actor: PlayerId) -> Option<Self> {
        Self::new(
            sim.rules(),
            sim.stock_ids(),
            sim.state(),
            sim.runtime(),
            actor,
        )
    }

    pub fn new(
        rules: &'a CompiledRules,
        stock_ids: StockIds,
        state: &'a GameState,
        runtime: &'a SimRuntime,
        actor: PlayerId,
    ) -> Option<Self> {
        let player = state.players().get(actor)?;
        Some(Self {
            rules,
            stock_ids,
            state,
            runtime,
            actor,
            player,
        })
    }

    #[inline]
    pub fn rules(&self) -> &'a CompiledRules {
        self.rules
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
        economy::stockpile::capacity(self.rules, self.state, self.player)
    }

    /// Amount that can be traded or spent without using reserved stock.
    pub fn available_strategic_resource(&self, resource: c6_core::ResourceKind) -> i32 {
        economy::stockpile::available(self.rules, self.state, self.player, resource)
    }

    #[inline]
    pub fn turn(&self) -> u32 {
        self.state.turn()
    }

    #[inline]
    pub fn map_width(&self) -> u16 {
        self.state.board().geometry().width()
    }

    #[inline]
    pub fn wraps_x(&self) -> bool {
        self.state.board().geometry().wrap_x()
    }

    #[inline]
    pub fn map_height(&self) -> u16 {
        self.state.board().geometry().height()
    }

    #[inline]
    pub fn plot_count(&self) -> usize {
        self.state.board().plot_count()
    }

    #[inline]
    pub fn distance(&self, a: PlotId, b: PlotId) -> u32 {
        self.state.board().geometry().distance(a, b)
    }

    #[inline]
    pub fn neighbors(&self, plot: PlotId) -> [PlotId; 6] {
        self.state.board().geometry().neighbors_raw(plot)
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
    pub fn own_tribe(&self, id: c6_core::TribeId) -> Option<&'a c6_state::Tribe> {
        if self.player.kind != PlayerKind::Barbarian {
            return None;
        }
        self.state.tribes().get(id.index())
    }

    #[inline]
    pub fn own_tribes(&self) -> impl Iterator<Item = (c6_core::TribeId, &'a c6_state::Tribe)> + '_ {
        self.state.camps().iter().filter_map(|camp| {
            let id = camp.tribe?;
            Some((id, self.own_tribe(id)?))
        })
    }

    pub fn expedition_at_objective(&self, id: c6_core::TribeId) -> bool {
        c6_sim::world::expedition_at_objective(self.state, self.actor, id)
    }

    pub fn tribe_rallied(&self, id: c6_core::TribeId) -> bool {
        c6_sim::world::tribe_rallied(self.state, self.actor, id)
    }

    pub fn own_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.state.units().get(id).filter(|u| u.owner == self.actor)
    }

    pub fn own_camps(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.state
            .camps()
            .iter()
            .filter(|_| self.player.kind == PlayerKind::Barbarian)
            .map(|camp| camp.plot)
    }

    #[inline]
    pub fn is_visible_camp(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.state.board().has_camp(plot)
    }

    #[inline]
    pub fn is_visible_village(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.state.board().has_village(plot)
    }

    #[inline]
    pub fn fallout(&self, plot: PlotId) -> Option<u32> {
        self.is_visible(plot).then(|| self.state.fallout(plot))
    }

    pub fn flight(&self, unit: UnitId) -> Option<&'a c6_state::air::Flight> {
        self.state
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor)?;
        self.state.flight(unit)
    }

    pub fn can_order_aircraft(&self, order: combat::air::Order) -> bool {
        combat::air::prepare(self.rules, self.state, self.actor, order).is_ok()
    }

    pub fn iter_park_sites(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.owned_cities()
            .flat_map(|(_, c)| c.territory.iter().copied())
            .filter(move |&north| {
                progression::parks::prepare(self.rules, self.state, self.actor, unit, north)
                    .is_some()
            })
    }

    pub fn iter_creation_slots(
        &self,
        creator: UnitId,
    ) -> impl Iterator<Item = c6_state::works::Slot> + '_ {
        use c6_state::works::Slot;
        self.owned_cities()
            .flat_map(move |(city, c)| {
                c.buildings.iter_ones().flat_map(move |i| {
                    let b = &self.rules.buildings[i];
                    (0..b.work_slots).map(move |index| Slot {
                        city,
                        building: b.kind,
                        index,
                    })
                })
            })
            .filter(move |&slot| {
                progression::works::validate(
                    self.rules,
                    self.state,
                    self.actor,
                    progression::works::Order::Create { creator, slot },
                )
                .is_ok()
            })
    }

    pub fn domestic_tourists(&self) -> i64 {
        progression::culture::domestic_tourists(self.state, self.actor)
    }

    pub fn visiting_tourists(&self) -> i64 {
        progression::culture::visiting_tourists(self.state, self.actor)
    }

    pub fn culturally_dominant_over(&self, target: PlayerId) -> bool {
        self.player.tourism.dominant_over.contains(target.index())
    }

    pub fn spy_promotions(&self, spy: u16) -> impl Iterator<Item = PromotionKind> + '_ {
        self.rules
            .promotions
            .iter()
            .map(|p| p.kind)
            .filter(move |&promotion| {
                self.can_order_spy(c6_sim::espionage::Order::Promote { spy, promotion })
            })
    }

    pub fn concert(&self, unit: UnitId) -> Option<progression::concerts::Concert> {
        progression::concerts::prepare(self.rules, self.state, self.actor, unit)
    }

    pub fn spy_capacity(&self) -> usize {
        c6_sim::espionage::capacity(self.rules, self.player)
    }

    pub fn can_order_spy(&self, order: c6_sim::espionage::Order) -> bool {
        c6_sim::espionage::validate(self.stock_ids, self.state, self.actor, order).is_ok()
    }

    pub fn founded_religions(&self) -> impl Iterator<Item = c6_core::ReligionId> + '_ {
        self.state.religions().iter().map(|(id, _)| id)
    }

    pub fn congress_resolutions(&self) -> &'a [c6_state::congress::Resolution] {
        &self.state.congress().resolutions
    }

    pub fn next_congress(&self) -> Option<u32> {
        let turn = self.state.congress().next_session;
        (turn > 0).then_some(turn)
    }

    /// Price in hundredths of gold, available only to the current suzerain.
    /// Quote in hundredths of gold for an observed plot next to our territory.
    pub fn plot_purchase_cost(&self, city: CityId, plot: PlotId) -> Option<i64> {
        if plot.index() >= self.plot_count() || !self.is_visible(plot) {
            return None;
        }
        c6_sim::economy::plot_purchase_cost(self.rules, self.state, self.actor, city, plot)
    }
    pub fn levy_cost(&self, city_state: PlayerId) -> Option<i64> {
        diplomacy::levy::cost(self.rules, self.state, self.actor, city_state)
    }

    pub fn iter_deals(&self) -> impl Iterator<Item = &'a c6_state::diplomacy::Deal> + '_ {
        self.state
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(self.actor).is_some())
    }

    pub fn relation(&self, other: PlayerId) -> Option<c6_state::Relation> {
        self.has_met(other)
            .then(|| self.state.diplomacy().get(self.actor, other))
    }

    pub fn is_at_war(&self, other: PlayerId) -> bool {
        self.state.is_at_war(self.actor, other)
    }

    #[inline]
    pub fn has_met(&self, other: PlayerId) -> bool {
        self.state.diplomacy().has_met(self.actor, other)
    }

    pub fn known_players(&self) -> Vec<(PlayerId, PlayerKind, bool)> {
        self.iter_known_players().collect()
    }

    pub fn iter_known_players(&self) -> impl Iterator<Item = (PlayerId, PlayerKind, bool)> + '_ {
        self.state
            .players()
            .iter()
            .filter(|&(id, p)| {
                id != self.actor && p.alive && self.state.diplomacy().has_met(self.actor, id)
            })
            .map(|(id, p)| (id, p.kind, self.state.is_at_war(self.actor, id)))
    }

    pub fn owned_units(&self) -> impl Iterator<Item = (UnitId, &'a Unit)> + '_ {
        self.player
            .units
            .iter()
            .filter_map(|&uid| self.state.units().get(uid).map(|u| (uid, u)))
    }

    pub fn owned_cities(&self) -> impl Iterator<Item = (CityId, &'a City)> + '_ {
        self.player
            .cities
            .iter()
            .filter_map(|&cid| self.state.cities().get(cid).map(|c| (cid, c)))
    }

    /// All currently visible foreign units (strictly fog-redacted).
    pub fn visible_foreign_units(&self) -> Vec<VisibleUnit> {
        self.iter_visible_foreign_units().collect()
    }

    pub fn iter_visible_foreign_units(&self) -> impl Iterator<Item = VisibleUnit> + '_ {
        self.runtime
            .visible_units(&self.player.visible)
            .filter_map(|id| {
                let u = self.state.units().get(id)?;
                (u.owner != self.actor
                    && c6_sim::visibility::sees_unit(self.rules, self.state, self.player, u))
                .then_some(VisibleUnit {
                    id,
                    owner: u.owner,
                    kind: u.kind,
                    plot: u.plot,
                    hp: u.hp,
                })
            })
    }

    /// All currently visible foreign cities (strictly fog-redacted).
    pub fn visible_foreign_cities(&self) -> Vec<VisibleCity> {
        self.iter_visible_foreign_cities().collect()
    }

    pub fn iter_visible_foreign_cities(&self) -> impl Iterator<Item = VisibleCity> + '_ {
        self.state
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
            .then(|| self.state.board().city_owner(plot))
            .flatten()
    }

    pub fn city_yields(&self, city: CityId) -> Yields {
        if self
            .state
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == self.actor)
        {
            economy::city_yields(self.rules, self.state, city)
        } else {
            Yields::ZERO
        }
    }

    pub fn pending_capture(&self) -> Option<CityId> {
        self.state
            .pending_capture()
            .filter(|_| self.state.active_player() == self.actor)
            .map(|capture| capture.city)
    }

    pub fn legal_dispositions(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = c6_sim::CaptureDisposition> + '_ {
        use c6_sim::CaptureDisposition::*;
        [Keep, Raze, Liberate, Reject]
            .into_iter()
            .filter(move |&choice| {
                lifecycle::ownership::validate_disposition(self.state, self.actor, city, choice)
                    .is_ok()
            })
    }

    /// Current expedition travel in light-years per activation.
    pub fn expedition_speed(&self) -> u16 {
        progression::space::speed(self.rules, self.state, self.actor)
    }

    pub fn available_dedications(&self) -> impl Iterator<Item = c6_rules::Dedication> + '_ {
        progression::ages::available(self.player)
    }

    pub fn obligations(&self) -> Vec<Obligation> {
        self.iter_obligations().collect()
    }

    pub fn iter_obligations(&self) -> impl Iterator<Item = Obligation> + '_ {
        c6_sim::engine::iter_obligations(self.rules, self.state, self.actor)
    }

    pub fn available_techs(&self) -> Vec<TechKind> {
        self.iter_available_techs().collect()
    }

    pub fn iter_available_techs(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.rules
            .techs
            .iter()
            .filter(|t| progression::can_research_tech(self.rules, self.state, self.actor, t.kind))
            .map(|t| t.kind)
    }

    pub fn available_civics(&self) -> Vec<CivicKind> {
        self.iter_available_civics().collect()
    }

    pub fn iter_available_civics(&self) -> impl Iterator<Item = CivicKind> + '_ {
        self.rules
            .civics
            .iter()
            .filter(|c| progression::can_research_civic(self.rules, self.state, self.actor, c.kind))
            .map(|c| c.kind)
    }

    pub fn available_governments(&self) -> Vec<GovernmentKind> {
        self.rules
            .governments
            .iter()
            .filter(|g| {
                progression::can_adopt_government(self.rules, self.state, self.actor, g.kind)
                    .is_ok()
            })
            .map(|g| g.kind)
            .collect()
    }

    pub fn available_policies(&self) -> Vec<PolicyKind> {
        self.rules
            .policies
            .iter()
            .filter(|pol| progression::policy_available(self.player, self.state.world_era(), pol))
            .map(|pol| pol.kind)
            .collect()
    }

    pub fn faith_building_cost(
        &self,
        city: CityId,
        building: c6_core::BuildingKind,
    ) -> Option<i64> {
        progression::religion::benefits::building_cost(
            self.rules, self.state, self.actor, city, building,
        )
        .ok()
    }

    pub fn producible_items(&self, city: CityId) -> Vec<ProductionItem> {
        self.iter_producible_items(city).collect()
    }

    /// Repairs, trainable units and constructible buildings, in menu order.
    pub fn iter_city_construction(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = ProductionItem> + '_ {
        use ProductionItem::*;
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let allowed = move |item: &ProductionItem| {
                    economy::can_produce(self.rules, self.state, city, *item).is_ok()
                };
                let repairs = c.districts.iter().copied().map(RepairDistrict).chain(
                    c.pillaged_buildings
                        .iter_ones()
                        .map(|i| RepairBuilding(self.rules.buildings[i].kind)),
                );
                let uniques = self
                    .player
                    .unique_units
                    .iter_ones()
                    .filter_map(|i| self.rules.units.get(i))
                    .filter(|d| d.flags.unique && d.trainable())
                    .map(|d| d.kind);
                let units = self.rules.trainable_units.iter().copied().chain(uniques);
                repairs
                    .chain(units.map(Unit))
                    .chain(self.rules.buildings.iter().map(|b| Building(b.kind)))
                    .filter(allowed)
            })
    }

    pub fn iter_district_sites(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| economy::district_sites(self.rules, self.state, c, self.player))
    }

    /// One representative legal site per district and wonder.
    pub fn iter_producible_items(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let projects = self
                    .rules
                    .projects
                    .iter()
                    .map(|p| ProductionItem::Project(p.kind))
                    .filter(move |item| {
                        economy::can_produce(self.rules, self.state, city, *item).is_ok()
                    });
                self.iter_city_construction(city)
                    .chain(economy::district_sites(
                        self.rules,
                        self.state,
                        c,
                        self.player,
                    ))
                    .chain(economy::wonder_sites(
                        self.rules,
                        self.state,
                        c,
                        self.player,
                    ))
                    .chain(projects)
            })
    }

    pub fn can_merge_units(&self, primary: UnitId, reinforcement: UnitId) -> bool {
        combat::formations::prepare(self.rules, self.state, self.actor, primary, reinforcement)
            .is_ok()
    }

    pub fn can_swap_units(&self, first: UnitId, second: UnitId) -> bool {
        movement::prepare_swap(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            first,
            second,
        )
        .is_ok()
    }

    /// Returns the immediate harvest reward, or None when the action is unavailable.
    pub fn builder_action_yields(
        &self,
        builder: UnitId,
        action: c6_sim::BuilderAction,
    ) -> Option<Yields> {
        economy::actions::prepare_builder_action(
            self.rules, self.state, self.actor, builder, action,
        )
        .ok()
        .map(|plan| plan.yields)
    }

    pub fn can_cross_tunnel(&self, unit: UnitId, to: PlotId) -> bool {
        movement::infrastructure::crossing(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
            to,
        )
        .is_ok()
    }

    pub fn can_escort(&self, guard: UnitId, charge: UnitId) -> bool {
        movement::can_escort(self.rules, self.state, self.actor, guard, charge)
    }

    /// A batch of observed queries with independent reusable search storage.
    pub fn spatial_queries(&self) -> movement::SpatialQueries<'a> {
        movement::SpatialQueries::new(self.rules, self.state, self.runtime, self.actor)
    }

    pub fn spatial_queries_with_scratch(
        &self,
        scratch: movement::SpatialScratch,
    ) -> movement::SpatialQueries<'a> {
        movement::SpatialQueries::with_scratch(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            scratch,
        )
    }

    pub fn legal_step_moves(&self, unit: UnitId) -> Vec<PlotId> {
        self.iter_legal_step_moves(unit).collect()
    }

    pub fn movement_allowance(&self, unit: UnitId) -> Option<c6_core::MovementPoints> {
        self.own_unit(unit)?;
        Some(movement::max_movement(self.rules, self.state, unit))
    }

    /// Validate one intended destination without evaluating the other edges.
    pub fn can_step(&self, unit: UnitId, to: PlotId) -> bool {
        movement::prepare_step(self.rules, self.state, self.runtime, self.actor, unit, to).is_ok()
    }

    pub fn iter_legal_step_moves(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.state
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor && !u.movement.is_zero())
            .into_iter()
            .flat_map(|u| self.state.board().geometry().neighbors_raw(u.plot))
            .filter_map(PlotId::into_option)
            .filter(move |&to| self.can_step(unit, to))
    }

    pub fn legal_attacks(&self, unit: UnitId) -> Vec<AttackOption> {
        self.iter_legal_attacks(unit).collect()
    }

    /// Resolve the visible defender, including a garrisoned city, before
    /// choosing a firing position. The caller need not be in range yet.
    pub fn visible_target(&self, mode: AttackMode, plot: PlotId) -> Option<combat::CombatTarget> {
        if plot.index() >= self.plot_count() || !self.is_visible(plot) {
            return None;
        }
        combat::resolve_target_on_plot(self.rules, self.state, self.runtime, self.actor, mode, plot)
    }

    /// A single attack legality check, without computing damage forecasts.
    pub fn can_attack(&self, unit: UnitId, mode: AttackMode, plot: PlotId) -> bool {
        plot.index() < self.plot_count()
            && self.is_visible(plot)
            && combat::prepare_unit_attack(
                self.rules,
                self.state,
                self.runtime,
                self.actor,
                unit,
                mode,
                plot,
            )
            .is_ok()
    }

    pub fn ring(&self, center: PlotId, radius: u16) -> impl Iterator<Item = PlotId> + '_ {
        let g = self.state.board().geometry();
        g.neighborhood(center, radius)
            .filter(move |&p| g.distance(center, p) == u32::from(radius))
    }

    /// Current maximum weapon reach, including range modifiers.
    pub fn attack_range(&self, unit: UnitId, mode: AttackMode) -> Option<u32> {
        let u = self.state.units().get(unit)?;
        (u.owner == self.actor && self.rules.unit(u.kind).supports_attack_mode(mode))
            .then(|| combat::attack_range(self.rules, self.state, u, mode))
    }

    pub fn iter_legal_attacks(&self, unit: UnitId) -> impl Iterator<Item = AttackOption> + '_ {
        self.state
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor && u.attacks_remaining > 0 && !u.movement.is_zero())
            .into_iter()
            .flat_map(move |u| {
                let def = self.rules.unit(u.kind);
                [
                    AttackMode::Melee,
                    AttackMode::Ranged,
                    AttackMode::Bombard,
                    AttackMode::Theological,
                ]
                .into_iter()
                .filter(move |&mode| def.supports_attack_mode(mode))
                .flat_map(move |mode| {
                    let range = combat::attack_range(self.rules, self.state, u, mode);
                    self.state
                        .board()
                        .geometry()
                        .in_radius(u.plot, range)
                        .skip(1)
                        .filter_map(move |(plot, _)| {
                            if !self.runtime.has_any_unit(plot)
                                && self.state.city_at_plot(plot).is_none()
                            {
                                return None;
                            }
                            let plan = combat::prepare_unit_attack(
                                self.rules,
                                self.state,
                                self.runtime,
                                self.actor,
                                unit,
                                mode,
                                plot,
                            )
                            .ok()?;
                            let target_hp = match plan.target {
                                combat::CombatTarget::Unit(id) => self.state.units().get(id)?.hp,
                                combat::CombatTarget::City(id) => self.state.cities().get(id)?.hp,
                            };
                            Some(AttackOption {
                                target: plan.target,
                                target_hp,
                                mode,
                                target_plot: plot,
                                forecast: combat::forecast_attack(
                                    self.rules,
                                    self.state,
                                    self.runtime,
                                    plan,
                                ),
                            })
                        })
                })
            })
    }

    pub fn legal_city_strikes(&self, city: CityId) -> Vec<UnitId> {
        self.iter_legal_city_strikes(city).collect()
    }

    pub fn iter_legal_city_strikes(&self, city: CityId) -> impl Iterator<Item = UnitId> + '_ {
        self.iter_site_strikes(combat::strikes::Site::City(city))
    }

    pub fn iter_legal_district_strikes(
        &self,
        district: c6_core::DistrictId,
    ) -> impl Iterator<Item = UnitId> + '_ {
        self.iter_site_strikes(combat::strikes::Site::District(district))
    }

    fn iter_site_strikes(&self, site: combat::strikes::Site) -> impl Iterator<Item = UnitId> + '_ {
        combat::strikes::origin(self.rules, self.state, self.actor, site)
            .into_iter()
            .flat_map(|(_, plot)| self.state.board().geometry().in_radius(plot, 2).skip(1))
            .filter(|&(plot, _)| self.is_visible(plot))
            .flat_map(|(plot, _)| self.runtime.units_at(plot))
            .filter(move |&id| {
                combat::strikes::prepare(self.rules, self.state, self.actor, site, id).is_ok()
            })
    }

    pub fn forecast_strike(
        &self,
        site: combat::strikes::Site,
        target: UnitId,
    ) -> Option<CombatForecast> {
        let plan =
            combat::strikes::prepare(self.rules, self.state, self.actor, site, target).ok()?;
        Some(combat::strikes::forecast(
            self.rules,
            self.state,
            self.runtime,
            plan,
        ))
    }

    pub fn can_found_city(&self, settler: UnitId) -> bool {
        lifecycle::can_found_city(self.rules, self.state, self.actor, settler).is_ok()
    }

    pub fn legal_improvements(&self, builder: UnitId) -> Vec<ImprovementKind> {
        self.rules
            .improvements
            .iter()
            .filter(|imp| {
                economy::can_build_improvement(
                    self.rules, self.state, self.actor, builder, imp.kind,
                )
                .is_ok()
            })
            .map(|imp| imp.kind)
            .collect()
    }

    pub fn legal_promotions(&self, unit: UnitId) -> Vec<PromotionKind> {
        self.iter_legal_promotions(unit).collect()
    }

    pub fn iter_legal_promotions(&self, unit: UnitId) -> impl Iterator<Item = PromotionKind> + '_ {
        self.state
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor && u.can_promote() && !u.movement.is_zero())
            .into_iter()
            .flat_map(move |u| {
                self.rules
                    .promotions
                    .iter()
                    .filter(move |p| progression::can_promote(self.rules, u, p.kind))
                    .map(|p| p.kind)
            })
    }

    pub fn can_declare_war(&self, target: PlayerId) -> bool {
        diplomacy::can_declare_war(self.state, self.actor, target).is_ok()
    }

    pub fn can_send_envoy(&self, city_state: PlayerId) -> bool {
        diplomacy::can_send_envoy(self.state, self.actor, city_state).is_ok()
    }

    pub fn gold_purchase_cost(&self, city: CityId, item: ProductionItem) -> Option<i64> {
        economy::gold_purchase_cost_hundredths(self.rules, self.state, city, item)
    }

    pub fn can_upgrade_unit(&self, unit: UnitId) -> bool {
        economy::actions::prepare_upgrade(self.rules, self.state, self.actor, unit).is_ok()
    }

    /// AI Targets only includes active Traders. An idle Trader can still
    /// be plundered explicitly when a military unit shares its tile.
    pub fn visible_occupation_target(&self, id: UnitId) -> Option<combat::occupation::Action> {
        use combat::occupation::Action;
        let target = self.state.units().get(id)?;
        let action = if self.rules.unit(target.kind).flags.is_trader {
            if !economy::trade::is_active_trader(self.state, id) {
                return None;
            }
            Action::Plunder
        } else {
            Action::Condemn
        };
        action
            .observed(self.rules, self.state, self.actor, target)
            .then_some(action)
    }

    pub fn can_condemn_heretic(&self, unit: UnitId) -> bool {
        combat::occupation::Action::Condemn
            .validate(self.rules, self.state, self.runtime, self.actor, unit)
            .is_ok()
    }

    pub fn can_plunder_trade_route(&self, unit: UnitId) -> bool {
        combat::occupation::Action::Plunder
            .validate(self.rules, self.state, self.runtime, self.actor, unit)
            .is_ok()
    }

    pub fn can_pillage(&self, unit: UnitId) -> bool {
        economy::actions::prepare_pillage(self.rules, self.state, self.actor, unit).is_ok()
    }

    pub fn iter_transfer_destinations(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        movement::transfer::destinations(self.rules, self.state, self.runtime, self.actor, unit)
    }

    pub fn legal_trade_destinations(&self, trader: UnitId) -> Vec<CityId> {
        economy::trade::legal_destinations(self.rules, self.state, self.actor, trader)
    }

    pub fn evangelizable_beliefs(&self, apostle: UnitId) -> impl Iterator<Item = BeliefId> + '_ {
        self.rules.beliefs.iter().map(|b| b.id).filter(move |&id| {
            progression::religion::can_evangelize(self.rules, self.state, self.actor, apostle, id)
                .is_ok()
        })
    }

    pub fn available_pantheons(&self) -> Vec<BeliefId> {
        if self.player.pantheon.is_some()
            || self.player.faith < progression::religion::PANTHEON_FAITH_COST
        {
            return Vec::new();
        }
        self.rules
            .beliefs
            .iter()
            .filter(|b| {
                b.kind == BeliefKind::Pantheon
                    && !self.state.pantheons_claimed().contains(b.id.index())
            })
            .map(|b| b.id)
            .collect()
    }

    pub fn can_assign_governor(&self, governor: GovernorKind, city: CityId) -> bool {
        diplomacy::loyalty::can_assign_governor(self.state, self.actor, governor, city).is_ok()
    }
}
