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
    pub mode: AttackMode,
    pub target_plot: PlotId,
    pub forecast: CombatForecast,
}

impl<'a> PlayerView<'a> {
    pub fn from_simulator(sim: &'a Simulator, actor: PlayerId) -> Option<Self> {
        Self::new(sim.rules(), sim.stock_ids(), sim.state(), sim.runtime(), actor)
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

    #[inline]
    pub fn turn(&self) -> u32 {
        self.state.turn()
    }

    #[inline]
    pub fn map_width(&self) -> u16 {
        self.state.board().geometry().width()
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
    pub fn is_visible_camp(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.state.board().has_camp(plot)
    }

    #[inline]
    pub fn is_visible_village(&self, plot: PlotId) -> bool {
        self.is_visible(plot) && self.state.board().has_village(plot)
    }

    #[inline]
    pub fn is_at_war(&self, other: PlayerId) -> bool {
        self.state.is_at_war(self.actor, other)
    }

    #[inline]
    pub fn has_met(&self, other: PlayerId) -> bool {
        self.state.diplomacy().has_met(self.actor, other)
    }

    pub fn known_players(&self) -> Vec<(PlayerId, PlayerKind, bool)> {
        self.state
            .players()
            .iter()
            .filter(|&(id, p)| {
                id != self.actor && p.alive && self.state.diplomacy().has_met(self.actor, id)
            })
            .map(|(id, p)| (id, p.kind, self.state.is_at_war(self.actor, id)))
            .collect()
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
        let mut out = Vec::new();
        for plot_idx in self.player.visible.iter_ones() {
            let plot = PlotId::from_index(plot_idx);
            for uid in self.runtime.units_at(plot) {
                if let Some(u) = self.state.units().get(uid)
                    && u.owner != self.actor
                {
                    out.push(VisibleUnit {
                        id: uid,
                        owner: u.owner,
                        kind: u.kind,
                        plot: u.plot,
                        hp: u.hp,
                    });
                }
            }
        }
        out
    }

    /// All currently visible foreign cities (strictly fog-redacted).
    pub fn visible_foreign_cities(&self) -> Vec<VisibleCity> {
        let mut out = Vec::new();
        for (cid, c) in self.state.cities().iter() {
            if c.owner != self.actor && self.is_visible(c.plot) {
                out.push(VisibleCity {
                    id: cid,
                    owner: c.owner,
                    plot: c.plot,
                    hp: c.hp,
                    max_hp: c.max_hp,
                    outer_hp: c.outer_hp,
                    population: c.population,
                });
            }
        }
        out
    }

    pub fn city_yields(&self, city: CityId) -> Yields {
        if self.state.cities().get(city).is_some_and(|c| c.owner == self.actor) {
            economy::city_yields(self.rules, self.state, city)
        } else {
            Yields::ZERO
        }
    }

    pub fn pending_capture(&self) -> Option<CityId> {
        self.state.pending_capture()
            .filter(|_| self.state.active_player() == self.actor)
            .map(|capture| capture.city)
    }

    pub fn legal_dispositions(&self, city: CityId) -> impl Iterator<Item = c6_sim::CaptureDisposition> + '_ {
        use c6_sim::CaptureDisposition::*;
        [Keep, Raze, Liberate].into_iter().filter(move |&choice| {
            lifecycle::ownership::validate_disposition(self.state, self.actor, city, choice).is_ok()
        })
    }

    pub fn obligations(&self) -> Vec<Obligation> {
        if let Some(city) = self.pending_capture() {
            return vec![Obligation::ResolveCapture(city)];
        }
        if !self.player.alive || self.player.kind != PlayerKind::Major {
            return Vec::new();
        }
        let mut out = Vec::new();
        if !self.player.cities.is_empty() {
            if self.player.current_tech.is_none() && !self.available_techs().is_empty() {
                out.push(Obligation::ChooseTech);
            }
            if self.player.current_civic.is_none() && !self.available_civics().is_empty() {
                out.push(Obligation::ChooseCivic);
            }
            for &cid in &self.player.cities {
                if self
                    .state
                    .cities()
                    .get(cid)
                    .is_some_and(|c| c.queue.is_empty())
                {
                    out.push(Obligation::ChooseProduction(cid));
                }
            }
        }
        out
    }

    pub fn available_techs(&self) -> Vec<TechKind> {
        self.rules
            .techs
            .iter()
            .filter(|t| progression::can_research_tech(self.rules, self.state, self.actor, t.kind))
            .map(|t| t.kind)
            .collect()
    }

    pub fn available_civics(&self) -> Vec<CivicKind> {
        self.rules
            .civics
            .iter()
            .filter(|c| progression::can_research_civic(self.rules, self.state, self.actor, c.kind))
            .map(|c| c.kind)
            .collect()
    }

    pub fn available_governments(&self) -> Vec<GovernmentKind> {
        self.rules
            .governments
            .iter()
            .filter(|g| progression::can_adopt_government(self.rules, self.state, self.actor, g.kind).is_ok())
            .map(|g| g.kind)
            .collect()
    }

    pub fn available_policies(&self) -> Vec<PolicyKind> {
        self.rules
            .policies
            .iter()
            .filter(|pol| {
                pol.prereq_civic.is_none_or(|c| self.player.has_civic(c))
                    && !pol.obsolete_civic.is_some_and(|c| self.player.has_civic(c))
            })
            .map(|pol| pol.kind)
            .collect()
    }

    pub fn producible_items(&self, city: CityId) -> Vec<ProductionItem> {
        let Some(c) = self.state.cities().get(city) else {
            return Vec::new();
        };
        if c.owner != self.actor {
            return Vec::new();
        }
        let mut items = Vec::new();
        for &id in &c.districts {
            let item = ProductionItem::RepairDistrict(id);
            if economy::can_produce(self.rules, self.state, city, item).is_ok() {
                items.push(item);
            }
        }
        for i in c.pillaged_buildings.iter_ones() {
            let item = ProductionItem::RepairBuilding(self.rules.buildings[i].kind);
            if economy::can_produce(self.rules, self.state, city, item).is_ok() {
                items.push(item);
            }
        }
        for u in &self.rules.units {
            let item = ProductionItem::Unit(u.kind);
            if economy::can_produce(self.rules, self.state, city, item).is_ok() {
                items.push(item);
            }
        }
        for b in &self.rules.buildings {
            let item = ProductionItem::Building(b.kind);
            if economy::can_produce(self.rules, self.state, city, item).is_ok() {
                items.push(item);
            }
        }
        for d in &self.rules.districts {
            if d.cost == 0 {
                continue;
            }
            if let Some(&plot) = c.territory.iter().find(|&&p| {
                economy::can_produce(
                    self.rules,
                    self.state,
                    city,
                    ProductionItem::District { kind: d.kind, plot: p },
                )
                .is_ok()
            }) {
                items.push(ProductionItem::District { kind: d.kind, plot });
            }
        }
        for pr in &self.rules.projects {
            let item = ProductionItem::Project(pr.kind);
            if economy::can_produce(self.rules, self.state, city, item).is_ok() {
                items.push(item);
            }
        }
        items
    }

    pub fn can_swap_units(&self, first: UnitId, second: UnitId) -> bool {
        movement::prepare_swap(self.rules, self.state, self.runtime, self.actor, first, second).is_ok()
    }

    /// Returns the immediate harvest reward, or None when the action is unavailable.
    pub fn builder_action_yields(&self, builder: UnitId, action: c6_sim::BuilderAction) -> Option<Yields> {
        economy::actions::prepare_builder_action(self.rules, self.state, self.actor, builder, action)
            .ok().map(|plan| plan.yields)
    }

    pub fn legal_step_moves(&self, unit: UnitId) -> Vec<PlotId> {
        let Some(u) = self.state.units().get(unit) else {
            return Vec::new();
        };
        if u.owner != self.actor || u.movement.is_zero() {
            return Vec::new();
        }
        self.state
            .board()
            .geometry()
            .neighbors_raw(u.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter(|&to| {
                movement::prepare_step(self.rules, self.state, self.runtime, self.actor, unit, to)
                    .is_ok()
            })
            .collect()
    }

    pub fn legal_attacks(&self, unit: UnitId) -> Vec<AttackOption> {
        let Some(u) = self.state.units().get(unit) else {
            return Vec::new();
        };
        if u.owner != self.actor || u.attacks_remaining == 0 || u.movement.is_zero() {
            return Vec::new();
        }
        let def = self.rules.unit(u.kind);
        let modes = [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard];
        let mut out = Vec::new();
        for mode in modes {
            if !def.supports_attack_mode(mode) {
                continue;
            }
            let range = if mode == AttackMode::Melee {
                1
            } else {
                def.range as u32
            };
            self.state
                .board()
                .geometry()
                .for_each_in_radius(u.plot, range, |plot, dist| {
                    if dist == 0 {
                        return;
                    }
                    if let Ok(plan) = combat::prepare_unit_attack(
                        self.rules,
                        self.state,
                        self.runtime,
                        self.actor,
                        unit,
                        mode,
                        plot,
                    ) {
                        let forecast =
                            combat::forecast_attack(self.rules, self.state, self.runtime, plan);
                        out.push(AttackOption {
                            mode,
                            target_plot: plot,
                            forecast,
                        });
                    }
                });
        }
        out
    }

    pub fn legal_city_strikes(&self, city: CityId) -> Vec<UnitId> {
        let Some(c) = self.state.cities().get(city) else {
            return Vec::new();
        };
        if c.owner != self.actor || c.ranged_attack_used || c.outer_max_hp == 0 {
            return Vec::new();
        }
        let mut targets = Vec::new();
        self.state
            .board()
            .geometry()
            .for_each_in_radius(c.plot, 2, |plot, dist| {
                if dist == 0 || !self.is_visible(plot) {
                    return;
                }
                for uid in self.runtime.units_at(plot) {
                    if self
                        .state
                        .units()
                        .get(uid)
                        .is_some_and(|u| self.state.is_at_war(self.actor, u.owner))
                    {
                        targets.push(uid);
                    }
                }
            });
        targets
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
                    self.rules,
                    self.state,
                    self.actor,
                    builder,
                    imp.kind,
                )
                .is_ok()
            })
            .map(|imp| imp.kind)
            .collect()
    }

    pub fn legal_promotions(&self, unit: UnitId) -> Vec<PromotionKind> {
        let Some(u) = self.state.units().get(unit) else {
            return Vec::new();
        };
        if u.owner != self.actor || u.movement.is_zero() || !u.can_promote() {
            return Vec::new();
        }
        let cls = self.rules.unit(u.kind).class;
        self.rules
            .promotions
            .iter()
            .filter(|pr| pr.unit_class == cls && !u.has_promotion(pr.kind))
            .map(|pr| pr.kind)
            .collect()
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

    pub fn can_pillage(&self, unit: UnitId) -> bool {
        economy::actions::prepare_pillage(self.rules, self.state, self.actor, unit).is_ok()
    }

    pub fn legal_trade_destinations(&self, trader: UnitId) -> Vec<CityId> {
        self.state
            .cities()
            .ids()
            .filter(|&cid| {
                economy::trade::can_establish_route(self.rules, self.state, self.actor, trader, cid)
                    .is_ok()
            })
            .collect()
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
