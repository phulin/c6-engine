//! Read-only view for controllers, restricted to information available to the actor.

mod climate;
mod congress;
mod deals;
mod deployment;
pub use deployment::DeploymentRegion;
mod espionage;
mod production;
mod religion;
mod research;
pub use production::ProductionForecast;
mod trade;
mod workers;
mod works;

use c6_core::{
    CityId, CivicKind, EntityId, ImprovementKind, PlayerId, PlotId, PolicyKind, PromotionKind,
    TechKind, UnitId, Yields,
};
use c6_rules::{AttackMode, CompiledRules, GovernorKind};
use c6_sim::state::{City, Player, PlayerKind, ProductionItem, RememberedPlot, Unit};
use c6_sim::{
    Obligation, Simulator,
    combat::{self, CombatForecast},
    diplomacy, economy, lifecycle, movement, progression,
};

/// Read-only view of the world from a single player's fog-of-war perspective.
pub struct PlayerView<'a> {
    sim: &'a Simulator,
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
            .then(|| c6_sim::Decision::preview(self.sim.state(), self.actor, choose))
    }
    pub fn from_simulator(sim: &'a Simulator, actor: PlayerId) -> Option<Self> {
        let player = sim.state().players().get(actor)?;
        Some(Self { sim, actor, player })
    }

    #[inline]
    pub fn rules(&self) -> &'a CompiledRules {
        self.sim.rules()
    }

    pub fn knowledge(&self) -> Option<&'a c6_sim::state::intelligence::Knowledge> {
        self.sim.state().intelligence().knowledge(self.actor)
    }

    #[inline]
    pub fn actor(&self) -> PlayerId {
        self.actor
    }

    #[inline]
    pub fn player(&self) -> &'a Player {
        self.player
    }

    /// Spendable amount before the display and trade caps, excluding reserved stock.
    pub fn available_strategic_resource(&self, resource: c6_core::ResourceKind) -> i32 {
        economy::stockpile::available(self.player, resource)
    }

    #[inline]
    pub fn game_speed(&self) -> c6_rules::GameSpeed {
        self.sim.state().game_speed()
    }
    pub fn world_era(&self) -> c6_rules::Era {
        self.sim.state().world_era()
    }

    /// Military, economic, diplomatic and wildcard capacities, including active modifiers.
    pub fn policy_slots(&self) -> [u8; 4] {
        progression::government::policy_slots(self.rules(), self.sim.state(), self.player)
    }

    pub fn turn(&self) -> u32 {
        self.sim.state().turn()
    }

    pub fn natural_wonder(&self, plot: PlotId) -> Option<c6_core::NaturalWonderKind> {
        self.is_discovered(plot)
            .then(|| self.sim.state().board().natural_wonder(plot))
            .flatten()
    }

    #[inline]
    pub fn map_width(&self) -> u16 {
        self.sim.state().board().geometry().width()
    }

    #[inline]
    pub fn wraps_x(&self) -> bool {
        self.sim.state().board().geometry().wrap_x()
    }

    #[inline]
    pub fn map_height(&self) -> u16 {
        self.sim.state().board().geometry().height()
    }

    #[inline]
    pub fn plot_count(&self) -> usize {
        self.sim.state().board().plot_count()
    }

    #[inline]
    pub fn distance(&self, a: PlotId, b: PlotId) -> u32 {
        self.sim.state().board().geometry().distance(a, b)
    }

    #[inline]
    pub fn neighbors(&self, plot: PlotId) -> [PlotId; 6] {
        self.sim.state().board().geometry().neighbors_raw(plot)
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
        self.sim.state().tribes().get(id.index())
    }

    #[inline]
    fn own_camp_records(&self) -> &'a [c6_sim::state::BarbarianCamp] {
        if self.player.kind == PlayerKind::Barbarian {
            self.sim.state().camps()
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
            self.sim.state().tribes()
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
        c6_sim::world::expedition_at_objective(self.rules(), self.sim.state(), self.actor, id)
    }

    pub fn tribe_rallied(&self, id: c6_core::TribeId) -> bool {
        c6_sim::world::tribe_rallied(self.rules(), self.sim.state(), self.actor, id)
    }

    /// Ordered membership is stable when a different escort's removal
    /// renumbers this group in the arena.
    pub fn own_group(&self, id: UnitId) -> Option<c6_sim::state::world_mut::escorts::EscortGroup> {
        self.own_unit(id)?;
        Some(self.sim.state().escort_group(id))
    }

    pub fn own_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.sim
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
        self.sim
            .state()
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
                        .sim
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
        self.sim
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
        self.is_visible(plot) && self.sim.state().board().has_camp(plot)
    }

    #[inline]
    pub fn is_visible_goody(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.sim.state().board().has_goody(plot)
    }

    pub fn is_visible_village(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.sim.state().board().has_village(plot)
    }

    #[inline]
    pub fn fallout(&self, plot: PlotId) -> Option<u32> {
        self.is_visible(plot)
            .then(|| self.sim.state().fallout(plot))
    }

    pub fn iter_park_sites(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.owned_cities()
            .flat_map(|(_, c)| c.territory.iter().copied())
            .filter(move |&north| {
                progression::parks::prepare(self.rules(), self.sim.state(), self.actor, unit, north)
                    .is_some()
            })
    }

    pub fn founded_religions(&self) -> impl Iterator<Item = c6_core::ReligionId> + '_ {
        self.sim.state().religions().iter().map(|(id, _)| id)
    }

    pub fn relation(&self, other: PlayerId) -> Option<c6_sim::state::Relation> {
        self.has_met(other)
            .then(|| self.sim.state().diplomacy().get(self.actor, other))
    }

    /// Declarations involving this seat, including inherited wars.
    /// Permanent hostility and first contact do not count as declarations.
    pub fn war_starts(&self) -> u32 {
        self.sim.state().diplomacy().war_starts(self.actor)
    }

    pub fn is_at_war(&self, other: PlayerId) -> bool {
        self.sim.state().is_at_war(self.actor, other)
    }

    #[inline]
    pub fn has_met(&self, other: PlayerId) -> bool {
        self.sim.state().diplomacy().has_met(self.actor, other)
    }

    pub fn iter_known_players(&self) -> impl Iterator<Item = (PlayerId, PlayerKind, bool)> + '_ {
        self.sim
            .state()
            .players()
            .iter()
            .filter(|&(id, p)| {
                id != self.actor && p.alive && self.sim.state().diplomacy().has_met(self.actor, id)
            })
            .map(|(id, p)| (id, p.kind, self.sim.state().is_at_war(self.actor, id)))
    }

    pub fn owned_units(&self) -> impl Iterator<Item = (UnitId, &'a Unit)> + '_ {
        self.player
            .units
            .iter()
            .filter_map(|&uid| self.sim.state().units().get(uid).map(|u| (uid, u)))
    }

    pub fn own_city(&self, id: CityId) -> Option<&'a City> {
        self.sim
            .state()
            .cities()
            .get(id)
            .filter(|city| city.owner == self.actor)
    }

    pub fn owned_cities(&self) -> impl Iterator<Item = (CityId, &'a City)> + '_ {
        self.player
            .cities
            .iter()
            .filter_map(|&cid| self.sim.state().cities().get(cid).map(|c| (cid, c)))
    }

    pub fn economy_revision(&self) -> c6_sim::state::EconomyRevision {
        self.sim.state().economy_revision(self.player)
    }
    pub fn sight_changes(
        &self,
        last: &mut c6_sim::state::SightRevision,
        plots: &mut c6_core::BitSet,
    ) -> bool {
        self.sim.state().sight_changes(self.actor, last, plots)
    }
    pub fn visible_units_on(&self, plot: PlotId) -> impl Iterator<Item = VisibleUnit> + '_ {
        let state = self.sim.state();
        state.units_at(plot).filter_map(move |id| {
            let u = state.units().get(id)?;
            (u.owner == self.actor
                || self.is_visible(plot)
                    && c6_sim::visibility::sees_unit(self.rules(), state, self.player, u))
            .then_some(VisibleUnit::at(u, plot))
        })
    }
    pub fn visible_city_at(&self, plot: PlotId) -> Option<(CityId, PlayerId)> {
        self.is_visible(plot)
            .then(|| {
                self.sim
                    .state()
                    .city_at_plot(plot)
                    .map(|(id, c)| (id, c.owner))
            })
            .flatten()
    }

    pub fn iter_visible_foreign_units(&self) -> impl Iterator<Item = VisibleUnit> + '_ {
        c6_sim::visibility::observed_units(self.sim.world(), self.player)
            .filter_map(|(u, plot)| (u.owner != self.actor).then_some(VisibleUnit::at(u, plot)))
    }

    pub fn iter_visible_foreign_cities(&self) -> impl Iterator<Item = VisibleCity> + '_ {
        self.sim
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
            .then(|| self.sim.state().board().city_owner(plot))
            .flatten()
    }

    pub fn city_yields(&self, city: CityId) -> Yields {
        if self
            .sim
            .state()
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == self.actor)
        {
            economy::city_yields(self.rules(), self.sim.state(), city)
        } else {
            Yields::ZERO
        }
    }

    pub fn pending_capture(&self) -> Option<CityId> {
        self.sim
            .state()
            .pending_capture()
            .filter(|_| self.sim.state().active_player() == self.actor)
            .map(|capture| capture.city)
    }

    pub fn available_dedications(&self) -> impl Iterator<Item = c6_rules::Dedication> + '_ {
        progression::ages::available(self.player, self.sim.state().world_era())
    }

    pub fn iter_obligations(&self) -> impl Iterator<Item = Obligation> + '_ {
        c6_sim::engine::iter_obligations(self.rules(), self.sim.state(), self.actor)
    }

    pub fn available_policies(&self) -> Vec<PolicyKind> {
        self.rules()
            .policies
            .iter()
            .filter(|pol| {
                progression::government::eligible(self.rules(), self.sim.state(), self.player, pol)
            })
            .map(|pol| pol.kind)
            .collect()
    }

    /// Hypothetical site based on remembered terrain and known city centers.
    pub fn observed_found_site(&self, plot: PlotId) -> bool {
        lifecycle::observed_found_site(self.rules(), self.sim.state(), self.actor, plot)
    }
    pub fn can_found_city(&self, settler: UnitId) -> bool {
        lifecycle::can_found_city(self.rules(), self.sim.state(), self.actor, settler).is_ok()
    }

    pub fn legal_improvements(&self, builder: UnitId) -> Vec<ImprovementKind> {
        self.rules()
            .available_improvements()
            .filter(|imp| {
                economy::can_build_improvement(
                    self.rules(),
                    self.sim.state(),
                    self.actor,
                    builder,
                    imp.kind,
                )
                .is_ok()
            })
            .map(|imp| imp.kind)
            .collect()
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
        diplomacy::can_send_envoy(self.sim.state(), self.actor, city_state).is_ok()
    }

    pub fn purchase_cost(
        &self,
        city: CityId,
        item: ProductionItem,
        currency: economy::Currency,
    ) -> Option<i64> {
        currency
            .quote(self.rules(), self.sim.state(), self.actor, city, item)
            .ok()
    }

    /// AI Targets only includes active Traders. An idle Trader can still
    /// be plundered explicitly when a military unit shares its tile.
    pub fn visible_occupation_target(&self, id: UnitId) -> Option<combat::occupation::Action> {
        use combat::occupation::Action;
        let target = self.sim.state().units().get(id)?;
        let action = if self.rules().unit(target.kind).flags.is_trader {
            if !economy::trade::is_active_trader(self.sim.state(), id) {
                return None;
            }
            Action::Plunder
        } else {
            Action::Condemn
        };
        action
            .observed(self.rules(), self.sim.state(), self.actor, target)
            .then_some(action)
    }

    pub fn can_occupy(&self, unit: UnitId, action: combat::occupation::Action) -> bool {
        action.validate(self.sim.world(), self.actor, unit).is_ok()
    }

    pub fn artifact_player_choices(&self) -> impl Iterator<Item = PlayerId> + '_ {
        c6_sim::progression::archaeology::choices(self.sim.state(), self.actor)
    }

    pub fn iter_coastal_raid_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        economy::coastal_raid::targets(self.sim.world(), self.actor, unit)
    }

    pub fn can_pillage(&self, unit: UnitId) -> bool {
        economy::actions::prepare_pillage(self.rules(), self.sim.state(), self.actor, unit).is_ok()
    }

    pub fn legal_trade_destinations(&self, trader: UnitId) -> Vec<CityId> {
        economy::trade::legal_destinations(self.rules(), self.sim.state(), self.actor, trader)
            .into_iter()
            .filter(|&id| {
                self.player.kind == PlayerKind::Major
                    || self
                        .sim
                        .state()
                        .cities()
                        .get(id)
                        .is_some_and(|c| c.owner == self.actor || self.is_visible(c.plot))
            })
            .collect()
    }

    pub fn can_assign_governor(&self, governor: GovernorKind, city: CityId) -> bool {
        diplomacy::loyalty::can_assign_governor(self.sim.state(), self.actor, governor, city)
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

impl VisibleUnit {
    fn at(u: &Unit, plot: PlotId) -> Self {
        Self {
            formation: u.formation,
            id: u.id,
            owner: u.owner,
            kind: u.kind,
            plot,
            hp: u.hp,
        }
    }
}
