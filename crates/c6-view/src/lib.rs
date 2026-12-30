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
    simulator: Option<&'a Simulator>,
    world: c6_sim::World<'a>,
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
        log: Option<&mut Vec<(u16, u16)>>,
        choose: impl FnOnce(&mut c6_sim::DecisionDraws) -> c6_sim::Command,
    ) -> Option<c6_sim::Decision> {
        (self.player.kind != PlayerKind::Major)
            .then(|| c6_sim::Decision::preview(self.world.state(), self.actor, log, choose))
    }
    pub fn from_simulator(sim: &'a Simulator, actor: PlayerId) -> Option<Self> {
        let mut view = Self::new(sim.world(), actor)?;
        view.simulator = Some(sim);
        Some(view)
    }

    pub fn new(world: c6_sim::World<'a>, actor: PlayerId) -> Option<Self> {
        let player = world.state().players().get(actor)?;
        Some(Self {
            simulator: None,
            world,
            actor,
            player,
        })
    }

    #[inline]
    pub fn rules(&self) -> &'a CompiledRules {
        self.world.rules()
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
        self.world.game_speed()
    }
    pub fn world_era(&self) -> c6_rules::Era {
        self.world.world_era()
    }

    /// Military, economic, diplomatic and wildcard capacities, including active modifiers.
    pub fn policy_slots(&self) -> [u8; 4] {
        progression::government::policy_slots(self.rules(), self.world.state(), self.player)
    }

    pub fn turn(&self) -> u32 {
        self.world.turn()
    }

    pub fn natural_wonder(&self, plot: PlotId) -> Option<c6_core::NaturalWonderKind> {
        self.is_discovered(plot)
            .then(|| self.world.board().natural_wonder(plot))
            .flatten()
    }

    #[inline]
    pub fn map_width(&self) -> u16 {
        self.world.board().geometry().width()
    }

    #[inline]
    pub fn wraps_x(&self) -> bool {
        self.world.board().geometry().wrap_x()
    }

    #[inline]
    pub fn map_height(&self) -> u16 {
        self.world.board().geometry().height()
    }

    #[inline]
    pub fn plot_count(&self) -> usize {
        self.world.board().plot_count()
    }

    #[inline]
    pub fn distance(&self, a: PlotId, b: PlotId) -> u32 {
        self.world.board().geometry().distance(a, b)
    }

    #[inline]
    pub fn neighbors(&self, plot: PlotId) -> [PlotId; 6] {
        self.world.board().geometry().neighbors_raw(plot)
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
        Some(self.world.escort_group(id))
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
        self.world.barbarian_captures().iter().copied().filter(|c| {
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
        self.is_visible(plot) && self.world.board().has_camp(plot)
    }

    #[inline]
    pub fn is_visible_goody(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.world.board().has_goody(plot)
    }

    pub fn is_visible_village(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.world.board().has_village(plot)
    }

    #[inline]
    pub fn fallout(&self, plot: PlotId) -> Option<u32> {
        self.is_visible(plot).then(|| self.world.fallout(plot))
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

    pub fn founded_religions(&self) -> impl Iterator<Item = c6_core::ReligionId> + '_ {
        self.world.religions().iter().map(|(id, _)| id)
    }

    pub fn relation(&self, other: PlayerId) -> Option<c6_sim::state::Relation> {
        self.has_met(other)
            .then(|| self.world.diplomacy().get(self.actor, other))
    }

    /// Declarations involving this seat, including inherited wars.
    /// Permanent hostility and first contact do not count as declarations.
    pub fn war_starts(&self) -> u32 {
        self.world.diplomacy().war_starts(self.actor)
    }

    pub fn is_at_war(&self, other: PlayerId) -> bool {
        self.world.is_at_war(self.actor, other)
    }

    #[inline]
    pub fn has_met(&self, other: PlayerId) -> bool {
        self.world.diplomacy().has_met(self.actor, other)
    }

    pub fn iter_known_players(&self) -> impl Iterator<Item = (PlayerId, PlayerKind, bool)> + '_ {
        self.world
            .players()
            .iter()
            .filter(|&(id, p)| {
                id != self.actor && p.alive && self.world.diplomacy().has_met(self.actor, id)
            })
            .map(|(id, p)| (id, p.kind, self.world.is_at_war(self.actor, id)))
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

    pub fn iter_visible_foreign_cities(&self) -> impl Iterator<Item = VisibleCity> + '_ {
        self.world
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
            .then(|| self.world.board().city_owner(plot))
            .flatten()
    }

    pub fn city_yields(&self, city: CityId) -> Yields {
        if self
            .world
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
            .pending_capture()
            .filter(|_| self.world.active_player() == self.actor)
            .map(|capture| capture.city)
    }

    /// All public offers, with this player's recruitment, pass and patronage terms.
    pub fn great_people(&self) -> impl Iterator<Item = progression::great_people::Choice> + '_ {
        progression::great_people::choices(self.rules(), self.world.state(), self.actor)
    }

    pub fn available_dedications(&self) -> impl Iterator<Item = c6_rules::Dedication> + '_ {
        progression::ages::available(self.player, self.world.world_era())
    }

    pub fn iter_obligations(&self) -> impl Iterator<Item = Obligation> + '_ {
        c6_sim::engine::iter_obligations(self.rules(), self.world.state(), self.actor)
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
            .available_improvements()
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

    pub fn purchase_cost(
        &self,
        city: CityId,
        item: ProductionItem,
        currency: economy::Currency,
    ) -> Option<i64> {
        currency
            .quote(self.rules(), self.world.state(), self.actor, city, item)
            .ok()
    }

    /// AI Targets only includes active Traders. An idle Trader can still
    /// be plundered explicitly when a military unit shares its tile.
    pub fn visible_occupation_target(&self, id: UnitId) -> Option<combat::occupation::Action> {
        use combat::occupation::Action;
        let target = self.world.units().get(id)?;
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

    pub fn can_occupy(&self, unit: UnitId, action: combat::occupation::Action) -> bool {
        action.validate(self.world, self.actor, unit).is_ok()
    }

    pub fn artifact_player_choices(&self) -> impl Iterator<Item = PlayerId> + '_ {
        c6_sim::progression::archaeology::choices(self.world.state(), self.actor)
    }

    pub fn iter_coastal_raid_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        economy::coastal_raid::targets(self.world, self.actor, unit)
    }

    pub fn can_pillage(&self, unit: UnitId) -> bool {
        economy::actions::prepare_pillage(self.rules(), self.world.state(), self.actor, unit)
            .is_ok()
    }

    pub fn legal_trade_destinations(&self, trader: UnitId) -> Vec<CityId> {
        economy::trade::legal_destinations(self.rules(), self.world.state(), self.actor, trader)
            .into_iter()
            .filter(|&id| {
                self.player.kind == PlayerKind::Major
                    || self
                        .world
                        .cities()
                        .get(id)
                        .is_some_and(|c| c.owner == self.actor || self.is_visible(c.plot))
            })
            .collect()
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
