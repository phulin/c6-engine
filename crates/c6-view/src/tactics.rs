use super::*;

impl<'a> PlayerView<'a> {
    /// This seat's tally against one known opponent, in 1/256 points.
    pub fn current_war_score_q8(&self, other: PlayerId) -> i32 {
        self.relation(other).map_or(0, |r| r.war_score_q8)
    }

    /// Defensive sites seen now. A visible city banner does not expose
    /// outlying districts still hidden by fog.
    pub fn visible_city_defenses(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = (PlotId, i32, i32)> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| self.is_visible(c.plot) && self.is_at_war(c.owner))
            .into_iter()
            .flat_map(move |c| {
                c.districts.iter().filter_map(move |&id| {
                    let d = self.state.districts().get(id)?;
                    if !self.is_visible(d.plot) {
                        return None;
                    }
                    let (strength, base) = combat::observed_defense(
                        self.rules,
                        self.state,
                        self.runtime,
                        self.actor,
                        d.plot,
                    )?;
                    Some((d.plot, strength, base))
                })
            })
    }

    pub fn can_release_raider(&self, tribe: c6_core::TribeId, unit: UnitId) -> bool {
        c6_sim::world::can_release_raider(self.rules, self.state, self.actor, tribe, unit)
    }
    /// Yield or recovery offered by the active unit's current plot.
    pub fn pillage_amount(&self, unit: UnitId) -> Option<i32> {
        economy::actions::prepare_pillage(self.rules, self.state, self.actor, unit)
            .ok()
            .map(|p| p.amount)
    }
    /// Whether the ship has the coastal raiding ability, even on a
    /// turn when there are no legal adjacent targets.
    pub fn conducts_coastal_raids(&self, unit: UnitId) -> bool {
        self.own_unit(unit).is_some_and(|u| {
            self.rules.unit(u.kind).domain == c6_rules::Domain::Sea
                && c6_sim::modifiers::has_ability(
                    self.rules,
                    self.state,
                    u,
                    c6_rules::RuleFlag::ConductCoastalRaid,
                )
        })
    }

    /// Explore the unit’s sight footprint from a known tile using only
    /// remembered obstructions. This does not reveal or update any plots.
    pub fn projected_sight(&self, unit: UnitId, from: PlotId, visit: impl FnMut(PlotId)) {
        c6_sim::visibility::projected_sight(self.rules, self.state, self.actor, unit, from, visit)
    }

    /// Latest combat signal per attacker and type received by this seat
    /// since it last ended an activation. Locations are event snapshots.
    pub fn combat_contacts(&self) -> &[c6_state::espionage::CombatContact] {
        self.player().espionage.contacts()
    }
    pub fn own_city_defense_profile(&self, city: CityId) -> Option<(i32, i32)> {
        if self.state.cities().get(city)?.owner != self.actor {
            return None;
        }
        combat::city_defense_profile(self.rules, self.state, self.runtime, city)
    }

    pub fn denounced_either_way(&self, other: PlayerId) -> bool {
        self.has_met(other)
            && [(self.actor, other), (other, self.actor)]
                .into_iter()
                .any(|(a, b)| {
                    self.state
                        .diplomacy()
                        .get(a, b)
                        .history
                        .denounced_on
                        .is_some()
                })
    }

    pub fn iter_visible_forces(&self) -> impl Iterator<Item = (VisibleUnit, PlayerKind)> + '_ {
        self.iter_visible_foreign_units()
            .filter_map(|u| Some((u, self.state.players().get(u.owner)?.kind)))
    }

    /// Whether an owned district is cut off from garrison healing by enemy troops.
    pub fn is_besieged(&self, id: c6_core::DistrictId) -> Option<bool> {
        let d = self.state.districts().get(id)?;
        (self.state.cities().get(d.city)?.owner == self.actor)
            .then(|| combat::besieged(self.rules, self.state, self.runtime, id))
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

    /// Plots another city can release to this city at no gold cost.
    pub fn iter_swappable_plots(&self, city: CityId) -> impl Iterator<Item = PlotId> + '_ {
        self.state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(|c| self.state.board().geometry().city_plots(c.plot))
            .filter(move |&p| economy::citizens::swap(self.state, self.actor, city, p).is_some())
    }

    /// City center and workable plots in city index order.
    pub fn managed_plots(&self, city: CityId) -> Option<Vec<economy::citizens::ManagedPlot>> {
        economy::citizens::managed_plots(self.rules, self.state, self.actor, city)
    }
    /// Number of citizens locked after the next assignment, zero for unlock.
    pub fn next_citizen_lock(&self, city: CityId, plot: PlotId) -> Option<u8> {
        economy::citizens::next_lock(self.rules, self.state, self.actor, city, plot)
    }
    pub fn can_contribute_building_production(&self, unit: UnitId) -> bool {
        economy::district_charge::prepare_building(self.rules, self.state, self.actor, unit)
            .is_some()
    }
    pub fn can_contribute_wonder_production(&self, unit: UnitId) -> bool {
        economy::district_charge::prepare_wonder(self.rules, self.state, self.actor, unit).is_some()
    }
    pub fn can_contribute_project_production(&self, unit: UnitId) -> bool {
        economy::district_charge::prepare_project(self.rules, self.state, self.actor, unit)
            .is_some()
    }
    pub fn can_contribute_district_production(&self, unit: UnitId) -> bool {
        economy::district_charge::prepare(self.rules, self.state, self.actor, unit).is_some()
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

    /// Best currently buildable road or railroad on this engineer's plot.
    pub fn buildable_route(&self, engineer: UnitId) -> Option<c6_core::RouteTier> {
        economy::routes::prepare(self.rules, self.stock_ids, self.state, self.actor, engineer)
            .map(|plan| plan.tier)
    }

    pub fn can_repair_route(&self, unit: UnitId) -> bool {
        economy::routes::repair(self.rules, self.state, self.actor, unit).is_some()
    }
    pub fn can_pillage_route(&self, unit: UnitId) -> bool {
        economy::routes::pillage(self.rules, self.state, self.actor, unit).is_ok()
    }
    pub fn can_build_adjacent(
        &self,
        builder: UnitId,
        plot: PlotId,
        improvement: ImprovementKind,
    ) -> bool {
        movement::infrastructure::can_build_adjacent(
            self.rules,
            self.state,
            self.actor,
            builder,
            plot,
            improvement,
        )
    }

    pub fn can_build_tunnel(&self, engineer: UnitId, mountain: PlotId) -> bool {
        movement::infrastructure::can_build_tunnel(
            self.rules, self.state, self.actor, engineer, mountain,
        )
    }

    /// Uses the last observed tunnel network. A hidden change can
    /// invalidate the crossing when the order actually executes.
    pub fn can_cross_tunnel(&self, unit: UnitId, to: PlotId) -> bool {
        self.spatial_queries().can_cross_tunnel(unit, to)
    }

    /// All members in formation order, including the selected unit.
    pub fn formation_members(&self, unit: UnitId) -> Option<impl Iterator<Item = UnitId>> {
        self.own_unit(unit)?;
        Some(self.state.escort_group(unit).members())
    }
    pub fn can_queue_move_to(&self, unit: UnitId, destination: PlotId) -> bool {
        movement::orders::can_move_to(self.rules, self.state, self.actor, unit, destination)
    }

    pub fn can_delete(&self, unit: UnitId) -> bool {
        movement::orders::can_delete(self.rules, self.state, self.actor, unit)
    }

    /// Cities in local component order, including reused vacancies.
    pub fn cities_in_slot_order(&self) -> impl Iterator<Item = (CityId, &'a City)> + '_ {
        self.player
            .cities_in_slot_order()
            .filter_map(|id| self.own_city(id).map(|c| (id, c)))
    }

    /// Recruitment and tactical passes scan live local slots, including
    /// replacements that took over an earlier vacancy.
    pub fn units_in_slot_order(&self) -> impl Iterator<Item = (UnitId, &'a Unit)> + '_ {
        self.player
            .units_in_slot_order()
            .filter_map(|id| self.own_unit(id).map(|u| (id, u)))
    }

    pub fn can_finish_moves(&self, unit: UnitId) -> bool {
        movement::orders::can_finish_moves(self.rules, self.state, self.actor, unit)
    }

    pub fn tactical_stop(&self, unit: UnitId, plot: PlotId, allow_capture: bool) -> bool {
        movement::orders::tactical_stop(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
            plot,
            allow_capture,
        )
    }

    pub fn needs_dispersion(&self) -> bool {
        movement::orders::needs_dispersion(self.rules, self.state, self.runtime, self.actor)
    }

    pub fn can_cancel(&self, unit: UnitId) -> bool {
        movement::orders::can_cancel(self.state, self.actor, unit)
    }

    pub fn can_wake(&self, unit: UnitId) -> bool {
        movement::orders::can_wake(self.state, self.actor, unit)
    }

    pub fn can_rest_repair(&self, unit: UnitId) -> bool {
        movement::orders::can_rest_repair(self.rules, self.state, self.runtime, self.actor, unit)
    }

    /// Project this unit's end-of-round healing under current conditions.
    pub fn unit_recovery(&self, unit: UnitId) -> Option<i16> {
        Some(movement::orders::recovery(
            self.rules,
            self.state,
            self.runtime,
            self.own_unit(unit)?,
        ))
    }

    pub fn can_heal(&self, unit: UnitId) -> bool {
        movement::orders::can_heal(self.rules, self.state, self.runtime, self.actor, unit)
    }

    pub fn can_skip(&self, unit: UnitId) -> bool {
        movement::orders::can_skip(self.rules, self.state, self.runtime, self.actor, unit)
    }

    pub fn can_sleep(&self, unit: UnitId) -> bool {
        movement::orders::can_sleep(self.rules, self.state, self.runtime, self.actor, unit)
    }

    /// Only the fixed operation's availability is observable.
    pub fn can_automate_explore(&self, unit: UnitId) -> bool {
        movement::exploration::can_automate_explore(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
        )
    }

    pub fn can_alert(&self, unit: UnitId) -> bool {
        movement::orders::can_alert(self.rules, self.state, self.runtime, self.actor, unit)
    }

    pub fn can_fortify(&self, unit: UnitId) -> bool {
        movement::orders::can_fortify(self.rules, self.state, self.runtime, self.actor, unit)
    }

    pub fn ready_to_move(&self, unit: UnitId) -> bool {
        movement::orders::ready_to_move(self.state, self.actor, unit)
    }

    pub fn can_escort(&self, guard: UnitId, charge: UnitId) -> bool {
        movement::can_escort(self.rules, self.state, self.actor, guard, charge)
    }

    /// A batch of observed queries with independent reusable search storage.
    pub fn spatial_queries(&self) -> movement::SpatialQueries<'a> {
        self.spatial_queries_with_scratch(Default::default())
    }

    pub fn spatial_queries_with_scratch(
        &self,
        scratch: movement::SpatialScratch,
    ) -> movement::SpatialQueries<'a> {
        if let Some(sim) = self.simulator {
            return movement::SpatialQueries::from_simulator(sim, self.actor, scratch);
        }
        movement::SpatialQueries::with_scratch(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            scratch,
        )
    }

    /// A foreign unit's faith is visible only while the unit itself is visible.
    pub fn unit_religion(&self, id: UnitId) -> Option<c6_core::ReligionId> {
        let u = self.state.units().get(id)?;
        if u.owner != self.actor
            && !c6_sim::visibility::sees_unit(self.rules, self.state, self.player, u)
        {
            return None;
        }
        u.religion
    }

    /// An Apostle retires when the quoted cost equals its remaining charges.
    pub fn inquisition_cost(&self, apostle: UnitId) -> Option<u8> {
        progression::religion::inquisition_cost(self.rules, self.state, self.actor, apostle).ok()
    }

    pub fn religious_healing(&self, unit: UnitId) -> impl Iterator<Item = (UnitId, i16)> + '_ {
        progression::religion::religious_healing(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
        )
    }

    pub fn can_religious_heal(&self, unit: UnitId) -> bool {
        self.religious_healing(unit).next().is_some()
    }

    /// Show the observable part of the conversion in execution order.
    pub fn convertible_barbarians(&self, unit: UnitId) -> impl Iterator<Item = UnitId> + '_ {
        progression::religion::conversion::targets(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
        )
        .into_iter()
        .filter(|&id| {
            self.state.units().get(id).is_some_and(|u| {
                c6_sim::visibility::sees_unit(self.rules, self.state, self.player, u)
            })
        })
    }

    pub fn can_convert_barbarians(&self, unit: UnitId) -> bool {
        self.convertible_barbarians(unit).next().is_some()
    }

    pub fn can_jump(&self, unit: UnitId, to: PlotId) -> bool {
        movement::can_jump(self.rules, self.state, self.runtime, self.actor, unit, to)
    }

    pub fn legal_step_moves(&self, unit: UnitId) -> Vec<PlotId> {
        self.iter_legal_step_moves(unit).collect()
    }

    /// Capture and levy can preserve the previous controller's embarkation
    /// permission. Only disclose the effective permission for our own units.
    pub fn can_embark(&self, unit: UnitId) -> bool {
        self.own_unit(unit).is_some() && movement::can_embark(self.rules, self.state, unit)
    }

    /// Capture provenance is replaced on recapture and never identifies
    /// an unmet player or a unit under another player's control.
    pub fn captured_from(&self, unit: UnitId) -> Option<PlayerId> {
        self.own_unit(unit)?;
        self.state
            .captured_from(unit)
            .filter(|&id| self.has_met(id))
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
            .filter(|u| u.owner == self.actor && (u.escort.is_some() || !u.movement.is_zero()))
            .into_iter()
            .flat_map(|u| {
                self.state
                    .board()
                    .geometry()
                    .neighbors_raw(self.state.formation_plot(u))
            })
            .filter_map(PlotId::into_option)
            .filter(move |&to| self.can_step(unit, to))
    }

    pub fn legal_attacks(&self, unit: UnitId) -> Vec<AttackOption> {
        self.iter_legal_attacks(unit).collect()
    }

    /// Resolve the visible defender, including a garrisoned city, before
    /// choosing a firing position. The caller need not be in range yet.
    pub fn visible_target(&self, mode: AttackMode, plot: PlotId) -> Option<combat::CombatTarget> {
        combat::resolve_target_on_plot(self.rules, self.state, self.runtime, self.actor, mode, plot)
    }

    /// Plot-level military target before the weapon's domain restrictions.
    pub fn visible_field_target(&self, plot: PlotId) -> Option<combat::CombatTarget> {
        combat::field_target(self.rules, self.state, self.runtime, self.actor, plot)
    }

    /// XP the acting unit keeps at forecast damage, up to its next promotion.
    pub fn attack_experience(&self, unit: UnitId, mode: AttackMode, plot: PlotId) -> Option<u16> {
        if plot.index() >= self.plot_count() || !self.is_visible(plot) {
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
        Some(combat::forecast_experience(
            self.rules,
            self.state,
            self.runtime,
            plan,
        ))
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

    /// Enumerate the hex disk, including its center, without reading terrain or occupants.
    pub fn plots_within(
        &self,
        center: PlotId,
        radius: u32,
    ) -> impl Iterator<Item = (PlotId, u32)> + '_ {
        self.state.board().geometry().in_radius(center, radius)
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
            .then(|| combat::attack_range(self.rules, self.state, self.runtime, u, mode))
    }

    pub fn iter_legal_attacks(&self, unit: UnitId) -> impl Iterator<Item = AttackOption> + '_ {
        self.iter_attacks_matching(unit, |_| true)
    }

    /// Check legality and resolve the actual defender before spending work
    /// on damage estimates for targets the caller would discard.
    pub fn iter_attacks_matching<'b>(
        &'b self,
        unit: UnitId,
        accept: impl Fn(&combat::AttackPlan) -> bool + Copy + 'b,
    ) -> impl Iterator<Item = AttackOption> + 'b {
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
                    let range = combat::attack_range(self.rules, self.state, self.runtime, u, mode);
                    self.state
                        .board()
                        .geometry()
                        .in_radius(combat::air::position(self.rules, self.state, u), range)
                        .skip(usize::from(def.domain != c6_rules::Domain::Air))
                        .filter_map(move |(plot, _)| {
                            if def.domain != c6_rules::Domain::Air
                                && !self.runtime.has_any_unit(plot)
                                && self.state.board().district(plot).is_none()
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
                            // Keep the full plan for damage, but the caller may
                            // only inspect support it can currently observe.
                            if !accept(&combat::AttackPlan {
                                defense: plan.defense.visible_to(
                                    self.rules,
                                    self.state,
                                    self.player,
                                ),
                                ..plan
                            }) {
                                return None;
                            }
                            let target_hp = match plan.target {
                                combat::CombatTarget::Unit(id) => self.state.units().get(id)?.hp,
                                combat::CombatTarget::City(id) => self.state.cities().get(id)?.hp,
                                combat::CombatTarget::District(id) => {
                                    self.state.districts().get(id)?.hp
                                }
                                combat::CombatTarget::Location(_) => 0,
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
                combat::strikes::prepare(self.rules, self.state, self.runtime, self.actor, site, id)
                    .is_ok()
            })
    }

    /// Average damage from defenses when the entire blast area is in sight.
    /// Revealed targets in fog can still be attacked.
    pub fn forecast_launch(
        &self,
        strike: combat::weapons::Strike,
    ) -> Option<combat::weapons::Forecast> {
        let board = self.state.board();
        if strike.target.index() >= board.plot_count()
            || !board
                .geometry()
                .in_radius(strike.target, strike.device.radius())
                .all(|(p, _)| self.is_visible(p))
        {
            return None;
        }
        combat::weapons::forecast(
            self.rules,
            self.stock_ids,
            self.state,
            self.runtime,
            self.actor,
            strike,
        )
        .ok()
    }

    pub fn forecast_strike(
        &self,
        site: combat::strikes::Site,
        target: UnitId,
    ) -> Option<CombatForecast> {
        let plan = combat::strikes::prepare(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            site,
            target,
        )
        .ok()?;
        Some(combat::strikes::forecast(
            self.rules,
            self.state,
            self.runtime,
            plan,
        ))
    }
}

/// Public combat properties of an observed opponent. Never retain the unit
/// reference or expose its orders, current movement, or formation links.
#[derive(Clone, Copy, Debug)]
pub struct VisibleThreat {
    pub unit: VisibleUnit,
    pub barbarian: bool,
    pub reach: Option<u32>,
    pub max_movement: c6_core::MovementPoints,
}

impl PlayerView<'_> {
    pub fn visible_threat(&self, id: UnitId) -> Option<VisibleThreat> {
        let u = self.state.units().get(id)?;
        if !self.is_at_war(u.owner)
            || !c6_sim::visibility::sees_unit(self.rules, self.state, self.player, u)
        {
            return None;
        }
        let def = self.rules.unit(u.kind);
        let reach = [AttackMode::Ranged, AttackMode::Bombard]
            .into_iter()
            .filter(|&m| def.supports_attack_mode(m))
            .map(|m| combat::observed_range(self.rules, self.state, self.runtime, u, m, self.actor))
            .max();
        Some(VisibleThreat {
            unit: VisibleUnit {
                formation: u.formation,
                id,
                owner: u.owner,
                kind: u.kind,
                plot: u.plot,
                hp: u.hp,
            },
            barbarian: self.state.players().get(u.owner)?.kind == PlayerKind::Barbarian,
            reach,
            max_movement: movement::observed_max_movement(self.rules, self.state, u, self.actor),
        })
    }

    /// Simulate the reverse exchange at the current firing position.
    /// This is a strength comparison, independent of remaining attacks,
    /// movement, and whether the target can currently reach that position.
    pub fn forecast_return(&self, unit: UnitId, opponent: UnitId) -> Option<CombatForecast> {
        self.forecast_return_at(unit, opponent, self.own_unit(unit)?.plot)
    }

    pub fn forecast_return_at(
        &self,
        unit: UnitId,
        opponent: UnitId,
        origin: PlotId,
    ) -> Option<CombatForecast> {
        let defender = self.own_unit(unit)?;
        if origin.index() >= self.plot_count() || !self.is_discovered(origin) {
            return None;
        }
        let enemy = self.state.units().get(opponent)?;
        let def = self.rules.unit(enemy.kind);
        if self.state.same_team(self.actor, enemy.owner)
            || !c6_sim::visibility::sees_unit(self.rules, self.state, self.player, enemy)
        {
            return None;
        }
        if def.domain == c6_rules::Domain::Air {
            return Some(
                self.forecast_air_defense_at(unit, opponent, origin)?
                    .strike
                    .combat,
            );
        }
        let mode = if self.rules.unit(defender.kind).religious_strength > 0 {
            if !def.flags.theological_attack
                || defender.religion.is_none()
                || enemy.religion.is_none()
                || defender.religion == enemy.religion
            {
                return None;
            }
            AttackMode::Theological
        } else {
            if !self.is_at_war(enemy.owner) || !def.is_combat() {
                return None;
            }
            [AttackMode::Melee, AttackMode::Bombard, AttackMode::Ranged]
                .into_iter()
                .find(|&m| def.supports_attack_mode(m))?
        };
        Some(combat::forecast_counter(
            self.rules,
            self.state,
            self.runtime,
            combat::AttackPlan {
                priority: false,
                defense: Default::default(),
                attacker: opponent,
                target: combat::CombatTarget::Unit(unit),
                target_plot: origin,
                mode,
            },
            self.actor,
        ))
    }

    pub fn owned_district_plots(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.owned_cities()
            .flat_map(|(_, c)| c.districts.iter())
            .filter_map(|&id| self.state.districts().get(id).map(|d| d.plot))
    }

    pub fn in_defensible_district(&self, unit: UnitId) -> bool {
        self.own_unit(unit)
            .and_then(|u| self.state.board().district(u.plot))
            .and_then(|id| self.state.districts().get(id))
            .is_some_and(|d| self.rules.district(d.kind).defensible)
    }

    pub fn visible_allied_district_plots(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.state
            .living_allies(self.actor)
            .filter_map(|(id, _)| self.state.players().get(id))
            .flat_map(|p| p.cities.iter())
            .filter_map(|&id| self.state.cities().get(id))
            .flat_map(|c| c.districts.iter())
            .filter_map(|&id| self.state.districts().get(id).map(|d| d.plot))
            .filter(|&plot| self.is_visible(plot))
    }
}

impl PlayerView<'_> {
    /// XP2's planner computes outgoing damage once per source and visible
    /// target. This is a hypothetical exchange. Use attack_origins and
    /// can_attack to validate the actual positions and orders.
    pub fn projected_attack(
        &self,
        unit: UnitId,
        mode: AttackMode,
        plot: PlotId,
    ) -> Option<AttackOption> {
        let u = self.own_unit(unit)?;
        let def = self.rules.unit(u.kind);
        if !def.supports_attack_mode(mode) || def.domain == c6_rules::Domain::Air {
            return None;
        }
        let target = if mode == AttackMode::Theological {
            if plot.index() >= self.plot_count() {
                return None;
            }
            combat::projected_target(self.rules, self.state, self.runtime, u, plot)?
        } else {
            self.visible_target(mode, plot)?
        };
        let target_hp = match target {
            combat::CombatTarget::Unit(id) => self.state.units().get(id)?.hp,
            combat::CombatTarget::City(id) => self.state.cities().get(id)?.hp,
            combat::CombatTarget::District(id) => self.state.districts().get(id)?.hp,
            _ => return None,
        };
        let plan = combat::AttackPlan {
            priority: false,
            attacker: unit,
            mode,
            target,
            target_plot: plot,
            defense: Default::default(),
        };
        Some(AttackOption {
            target,
            target_hp,
            mode,
            target_plot: plot,
            forecast: if mode == AttackMode::Theological {
                combat::forecast_counter(self.rules, self.state, self.runtime, plan, self.actor)
            } else {
                combat::forecast_attack(self.rules, self.state, self.runtime, plan)
            },
        })
    }
}

impl PlayerView<'_> {
    /// Assignment uses remaining garrison HP even when the planner
    /// simulated the attack before another formation damaged the site.
    pub fn assault_health(&self, plot: PlotId, target: combat::CombatTarget) -> Option<i16> {
        if self.assault_site(plot)?.target != target {
            return None;
        }
        match target {
            combat::CombatTarget::City(id) => Some(self.state.cities().get(id)?.hp),
            combat::CombatTarget::District(id) => Some(self.state.districts().get(id)?.hp),
            _ => None,
        }
    }

    pub fn assault_site(&self, plot: PlotId) -> Option<combat::strikes::AssaultSite> {
        combat::strikes::assault_site(self.rules, self.state, self.actor, plot)
    }

    /// The city banner shows the siege icon even to foreign observers.
    /// Only publish this aggregate for a currently visible hostile center.
    pub fn visible_siege(&self, plot: PlotId) -> Option<bool> {
        let combat::CombatTarget::City(_) = self.assault_site(plot)?.target else {
            return None;
        };
        let district = self.state.board().district(plot)?;
        Some(combat::besieged(
            self.rules,
            self.state,
            self.runtime,
            district,
        ))
    }

    pub fn projected_site_return(&self, unit: UnitId, plot: PlotId) -> Option<CombatForecast> {
        self.projected_site_return_at(unit, plot, self.own_unit(unit)?.plot)
    }

    pub fn projected_site_return_at(
        &self,
        unit: UnitId,
        plot: PlotId,
        origin: PlotId,
    ) -> Option<CombatForecast> {
        self.own_unit(unit)?;
        if origin.index() >= self.plot_count() || !self.is_discovered(origin) {
            return None;
        }
        combat::strikes::projected_return(self.rules, self.state, self.runtime, unit, plot, origin)
    }

    pub fn exerts_control(&self, unit: UnitId) -> bool {
        self.own_unit(unit)
            .is_some_and(|u| movement::exerts_control(self.rules, self.state, u))
    }
}

impl PlayerView<'_> {
    /// Raw unit ratings only. Operation team estimates omit exchange
    /// modifiers, fortification, injuries and terrain.
    pub fn observed_weapon(&self, id: UnitId, method: AttackMode) -> Option<i32> {
        let u = self.state.units().get(id)?;
        (u.owner == self.actor || combatant_visible(self, u))
            .then(|| combat::weapon_strength(self.rules, self.state, u, method))
    }

    /// Owned-unit inputs to XP2 promotion analysis. Cost is the current
    /// player cost before city discounts or military formation pricing.
    pub fn current_unit_cost(&self, id: UnitId) -> Option<i32> {
        Some(c6_sim::economy::current_unit_cost(
            self.rules,
            self.state,
            self.actor,
            self.own_unit(id)?.kind,
        ))
    }
    pub fn unit_sight(&self, id: UnitId) -> Option<u32> {
        Some(c6_sim::visibility::sight_range(
            self.rules,
            self.state,
            self.own_unit(id)?,
        ))
    }
    pub fn can_attack_after_moving(&self, id: UnitId) -> bool {
        self.own_unit(id)
            .is_some_and(|u| combat::can_attack_after_moving(self.rules, self.state, u))
    }

    /// Strength used to evaluate local danger for an owned unit.
    pub fn influence_strength(&self, id: UnitId) -> Option<i32> {
        Some(combat::influence_strength(
            self.rules,
            self.state,
            self.own_unit(id)?,
        ))
    }

    /// Current wall batteries in range of an owned unit. A prediction
    /// for the next attack ignores line of fire and spent shots.
    pub fn threatening_batteries(&self, id: UnitId) -> impl Iterator<Item = i32> + '_ {
        self.own_unit(id)
            .into_iter()
            .flat_map(|u| self.state.board().geometry().in_radius(u.plot, 2).skip(1))
            .filter_map(|(p, _)| {
                let site = self.assault_site(p)?;
                site.armed.then_some(site.strike_strength)
            })
    }

    /// Base moves in the current domain, before individual speed modifiers.
    pub fn base_moves(&self, id: UnitId) -> Option<u32> {
        self.own_unit(id)
            .map(|u| movement::base_moves(self.rules, self.state, u))
    }

    pub fn own_layer_support(&self, id: UnitId) -> bool {
        let Some(u) = self.own_unit(id) else {
            return false;
        };
        let layer = self.rules.unit(u.kind).layer_mask();
        self.neighbors(u.plot)
            .into_iter()
            .filter(|p| p.is_some())
            .any(|p| {
                self.runtime.units_at(p).any(|id| {
                    self.own_unit(id)
                        .is_some_and(|a| self.rules.unit(a.kind).layer_mask() == layer)
                })
            })
    }
}

fn combatant_visible(v: &PlayerView<'_>, u: &Unit) -> bool {
    v.is_at_war(u.owner) && c6_sim::visibility::sees_unit(v.rules, v.state, v.player, u)
}

#[test]
fn war_history_exposes_only_the_observers_direction_after_contact() {
    use c6_rules::Leader;
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let mut log = c6_state::DeltaLog::new();
    let [a, b] = [0, 1].map(PlayerId::new);
    let mut w = s.world_mut(&mut log);
    w.change_war_score_q8(a, b, 17);
    w.change_war_score_q8(b, a, -24);
    let observe = |s: &GameState, actor, other| {
        let sim = Simulator::from_snapshot(s.clone());
        PlayerView::from_simulator(&sim, actor)
            .unwrap()
            .current_war_score_q8(other)
    };
    assert_eq!(observe(w.state(), a, b), 0);
    w.set_met(a, b);
    assert_eq!(observe(w.state(), a, b), 17);
    assert_eq!(observe(w.state(), b, a), -24);
}
