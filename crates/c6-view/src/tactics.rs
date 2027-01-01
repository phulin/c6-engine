use super::*;

impl<'a> PlayerView<'a> {
    // Targets checks both current ownership and damage on revealed improvements.
    pub fn npc_improvement_target(&self, plot: PlotId) -> bool {
        let b = self.sim.state().board();
        self.player.kind != PlayerKind::Major
            && self.is_discovered(plot)
            && b.improvement(plot).is_some()
            && !b.is_improvement_pillaged(plot)
            && b.owner(plot).is_some_and(|owner| self.is_at_war(owner))
    }

    pub fn closer_air_base(&self, unit: UnitId, goal: PlotId) -> Option<combat::air::Order> {
        combat::air::closer_base(self.sim.state(), self.actor, unit, goal)
    }

    pub fn can_order_air_attack(&self, unit: UnitId, plot: PlotId) -> bool {
        self.is_discovered(plot)
            && combat::plot_order(self.sim.state(), self.actor, unit, plot, true).is_ok()
    }

    // OperationTeam projects on the live map, including water under fog.
    // Only the major-civ settler team uses SafeRallyPoint.
    pub fn npc_rally(&self, candidate: PlotId, target: PlotId, naval: bool) -> Option<PlotId> {
        let b = self.sim.state().board();
        let g = b.geometry();
        if self.player.kind == PlayerKind::Major
            || candidate.index() >= g.plot_count()
            || target.index() >= g.plot_count()
        {
            return None;
        }
        if naval
            && !b.terrain(candidate).is_water()
            && let Some(water) = g.neighborhood(target, 3).find(|&p| b.terrain(p).is_water())
        {
            return Some(water);
        }
        (!b.is_impassable(candidate) && b.owner(candidate).is_none_or(|id| id == self.actor))
            .then_some(candidate)
    }

    pub fn npc_defensive_bribe(&self) -> Option<c6_sim::CombatOrder> {
        if self.player.kind != PlayerKind::CityState {
            return None;
        }
        Some(c6_sim::CombatOrder::ClanDeal {
            camp: c6_sim::world::defensive_bribe(self.sim.state(), self.actor)?,
            deal: c6_rules::barbarians::ClanDeal::Bribe,
        })
    }

    pub fn npc_raid_coast(&self, plot: PlotId) -> bool {
        self.player.kind != PlayerKind::Major
            && self.is_discovered(plot)
            && c6_sim::world::ocean_coast(self.sim.state().board(), plot)
    }

    /// Operation targets use the current district on a revealed plot,
    /// including a district completed since the last sighting.
    pub fn npc_district_contact(&self, plot: PlotId) -> Option<PlayerId> {
        if self.player.kind == PlayerKind::Major || !self.is_discovered(plot) {
            return None;
        }
        let s = self.sim.state();
        let d = s.districts().get(s.board().district(plot)?)?;
        let owner = s.cities().get(d.city)?.owner;
        let def = s.rules().district(d.kind);
        let target = def.role == c6_rules::DistrictRole::Center
            || d.completed && !d.pillaged && (d.max_hp > 0 || def.specialty);
        (target && self.is_at_war(owner)).then_some(owner)
    }

    pub fn npc_active_district(&self, plot: PlotId) -> bool {
        if self.player.kind == PlayerKind::Major || !self.is_discovered(plot) {
            return false;
        }
        let s = self.sim.state();
        s.board()
            .district(plot)
            .and_then(|id| s.districts().get(id))
            .is_some_and(|d| d.completed && !d.pillaged)
    }
    /// Native local resource counts use the working city's owner-local
    /// ID and the beneficiary's resource visibility, even across borders.
    pub fn npc_local_resources(
        &self,
        city: &c6_sim::state::City,
    ) -> impl Iterator<Item = c6_core::ResourceKind> + '_ {
        let s = self.sim.state();
        let b = s.board();
        let visibility = s.resource_visibility(city.owner);
        let (id, center) = (city.id, city.plot);
        b.geometry().city_plots(center).filter_map(move |p| {
            let k = b.resource(p)?;
            (self.distance(center, p) <= c6_sim::economy::CITY_WORK_RADIUS
                && self.npc_local_city_match(id, p)
                && b.improvement(p).is_some()
                && !b.is_improvement_pillaged(p)
                && visibility.as_ref()?.sees_resource(self.rules().resource(k)))
            .then_some(k)
        })
    }

    pub fn npc_local_city_match(&self, city: c6_core::CityId, plot: PlotId) -> bool {
        if self.player.kind == PlayerKind::Major {
            return false;
        }
        let s = self.sim.state();
        let key = |id| {
            s.players()
                .get(s.cities().get(id)?.owner)?
                .local_city_id(id)
        };
        key(city).is_some_and(|id| s.board().city_owner(plot).and_then(key) == Some(id))
    }
    pub fn recent_enemies(&self) -> impl Iterator<Item = VisibleUnit> + '_ {
        let mut contacts: Vec<_> =
            c6_sim::visibility::recent_enemies(self.sim.state(), self.player)
                .map(|u| VisibleUnit::at(&u, u.plot))
                .collect();
        contacts.sort_by_key(|u| (u.owner, self.rules().unit(u.kind).collection_index));
        contacts.into_iter()
    }

    pub fn scout_village(&self, plot: PlotId) -> bool {
        self.player.kind == PlayerKind::Barbarian
            && self.is_discovered(plot)
            && self.sim.state().board().has_goody(plot)
    }

    pub fn observed_formation_bonus(&self, owner: PlayerId) -> i32 {
        if (self.actor == owner || self.has_met(owner))
            && self
                .sim
                .state()
                .players()
                .get(owner)
                .is_some_and(|p| p.leader == Some(c6_rules::Leader::Shaka))
        {
            5
        } else {
            0
        }
    }

    pub fn rampage_city(&self, tribe: c6_core::TribeId) -> Option<PlotId> {
        let t = self.own_tribe(tribe)?;
        self.sim.state().clan_claim_counter()?;
        let owner = t.rampage_target?;
        let s = self.sim.state();
        let candidate = |id| {
            let c = s.cities().get(id)?;
            let distance = self.distance(c.plot, t.camp);
            (c.owner == owner && distance <= 16).then_some((distance, c.plot))
        };
        t.delivered
            .iter()
            .chain(&t.raided)
            .filter(|r| r.owner == owner)
            .filter_map(|r| candidate(r.city))
            .min_by_key(|v| v.0)
            .or_else(|| {
                s.players()
                    .get(owner)?
                    .cities_in_slot_order()
                    .filter_map(candidate)
                    .min_by_key(|v| v.0)
            })
            .map(|v| v.1)
    }

    /// IsCityThreatenedNode looks up the city owning the operation's
    /// objective, including when a third party has captured it.
    pub fn retaliation_target(&self, home: CityId) -> Option<(CityId, PlayerId)> {
        if self.player.kind != PlayerKind::FreeCities {
            return None;
        }
        let raid = self
            .own_city(home)?
            .identity
            .independent
            .as_ref()?
            .retaliation
            .as_ref()?;
        let state = self.sim.state();
        let id = state.board().city_owner(raid.plot)?;
        Some((id, state.cities().get(id)?.owner))
    }

    /// NPC operations resolve the owner of each revealed defensive district
    /// independently of the city center's visibility.
    pub fn retaliation_defenses(
        &self,
    ) -> impl Iterator<Item = (CityId, PlayerId, PlotId, i32, i32)> + '_ {
        let s = self.sim.state();
        s.players()
            .iter()
            .filter(|(_, p)| p.alive)
            .flat_map(|(_, p)| p.cities_in_slot_order())
            .filter_map(move |id| {
                let c = s.cities().get(id)?;
                if self.player.kind == PlayerKind::Major || !self.is_at_war(c.owner) {
                    return None;
                }
                let defense = c
                    .districts
                    .iter()
                    .filter_map(|&d| {
                        let plot = s.districts().get(d)?.plot;
                        if !self.is_discovered(plot) {
                            return None;
                        }
                        Some(combat::observed_defense(self.sim.state(), self.actor, plot)?.0)
                    })
                    .max()?;
                Some((
                    id,
                    c.owner,
                    c.plot,
                    defense,
                    i32::from(s.players().get(c.owner)?.highest_melee_strength),
                ))
            })
    }

    /// Defensive sites seen now. A visible city banner does not expose
    /// outlying districts still hidden by fog.
    pub fn visible_city_defenses(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = (PlotId, i32, i32)> + '_ {
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| self.is_visible(c.plot) && self.is_at_war(c.owner))
            .into_iter()
            .flat_map(move |c| {
                c.districts.iter().filter_map(move |&id| {
                    let d = self.sim.state().districts().get(id)?;
                    if !self.is_visible(d.plot) {
                        return None;
                    }
                    let (strength, base) =
                        combat::observed_defense(self.sim.state(), self.actor, d.plot)?;
                    Some((d.plot, strength, base))
                })
            })
    }

    pub fn raid_bids(&self, id: c6_core::TribeId) -> Vec<UnitId> {
        c6_sim::world::raid_bids(self.sim.state(), self.actor, id)
    }
    /// Yield or recovery offered by the active unit's current plot.
    pub fn pillage_amount(&self, unit: UnitId) -> Option<i32> {
        economy::actions::prepare_pillage(self.sim.state(), self.actor, unit)
            .ok()
            .map(|p| p.amount)
    }
    /// Whether the ship has the coastal raiding ability, even on a
    /// turn when there are no legal adjacent targets.
    pub fn conducts_coastal_raids(&self, unit: UnitId) -> bool {
        self.own_unit(unit).is_some_and(|u| {
            self.rules().unit(u.kind).domain == c6_rules::Domain::Sea
                && c6_sim::modifiers::has_ability(
                    self.sim.state(),
                    u,
                    c6_rules::RuleFlag::ConductCoastalRaid,
                )
        })
    }

    /// Latest combat signal per attacker and type received by this seat
    /// since it last ended an activation. Locations are event snapshots.
    pub fn combat_contacts(&self) -> &[c6_sim::state::espionage::CombatContact] {
        self.player().espionage.contacts()
    }
    pub fn own_city_defense_profile(&self, city: CityId) -> Option<(i32, i32)> {
        if self.sim.state().cities().get(city)?.owner != self.actor {
            return None;
        }
        combat::city_defense_profile(self.sim.state(), city)
    }

    /// The minor wall evaluation compares ungarrisoned defense with
    /// hostile major training records. Expose only the two predicates
    /// used by CityBuild, without revealing any foreign roster or rating.
    pub fn minor_wall_pressure(&self, city: CityId) -> Option<(bool, bool)> {
        if !matches!(
            self.player.kind,
            PlayerKind::CityState | PlayerKind::FreeCities
        ) {
            return None;
        }
        let (defense, _) = self.own_city_threat_profile(city)?;
        let mut major_war = false;
        let mut outmatched = false;
        for (id, player) in self
            .sim
            .state()
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        {
            let war = self.sim.state().is_at_war(self.actor, id);
            major_war |= war;
            outmatched |= (war || self.denounced_either_way(id))
                && i32::from(player.highest_melee_strength) > defense;
        }
        Some((major_war, outmatched))
    }

    pub fn denounced_either_way(&self, other: PlayerId) -> bool {
        self.has_met(other)
            && [(self.actor, other), (other, self.actor)]
                .into_iter()
                .any(|(a, b)| {
                    self.sim
                        .state()
                        .diplomacy()
                        .get(a, b)
                        .history
                        .denounced_on
                        .is_some()
                })
    }

    pub fn iter_visible_forces(&self) -> impl Iterator<Item = (VisibleUnit, PlayerKind)> + '_ {
        self.iter_visible_foreign_units()
            .filter_map(|u| Some((u, self.sim.state().players().get(u.owner)?.kind)))
            .chain(
                self.owned_units()
                    .map(|(_, u)| (VisibleUnit::at(u, u.plot), self.player.kind)),
            )
            .filter(|(u, _)| self.rules().unit(u.kind).on_primary_layer())
    }

    pub fn hostile_major(&self, owner: PlayerId) -> bool {
        self.is_at_war(owner)
            && self
                .sim
                .state()
                .players()
                .get(owner)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    }

    pub fn can_merge_units(&self, primary: UnitId, reinforcement: UnitId) -> bool {
        combat::formations::prepare(self.sim.state(), self.actor, primary, reinforcement).is_ok()
    }

    pub fn can_swap_units(&self, first: UnitId, second: UnitId) -> bool {
        self.own_unit(second)
            .is_some_and(|u| self.swap_partner_at(first, u.plot) == Some(second))
    }

    /// Returns the immediate harvest reward, or None when the action is unavailable.
    pub fn builder_action_yields(
        &self,
        builder: UnitId,
        action: c6_sim::BuilderAction,
    ) -> Option<Yields> {
        economy::actions::prepare_builder_action(self.sim.state(), self.actor, builder, action)
            .ok()
            .map(|plan| plan.yields)
    }

    /// All members in formation order, including the selected unit.
    pub fn formation_members(&self, unit: UnitId) -> Option<impl Iterator<Item = UnitId>> {
        self.own_unit(unit)?;
        Some(self.sim.state().escort_group(unit).members())
    }
    pub fn can_queue_move_to(&self, unit: UnitId, destination: PlotId) -> bool {
        movement::orders::can_move_to(self.sim.state(), self.actor, unit, destination)
    }

    pub fn can_delete(&self, unit: UnitId) -> bool {
        movement::orders::can_delete(self.sim.state(), self.actor, unit)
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
        movement::orders::can_finish_moves(self.sim.state(), self.actor, unit)
    }

    pub fn friendly_blocker(&self, unit: UnitId, plot: PlotId) -> bool {
        movement::orders::friendly_blocker(self.sim.state(), self.actor, unit, plot)
    }

    pub fn tactical_stop(&self, unit: UnitId, plot: PlotId, allow_capture: bool) -> bool {
        movement::orders::tactical_stop(self.sim.state(), self.actor, unit, plot, allow_capture)
    }

    pub fn needs_dispersion(&self) -> bool {
        movement::orders::needs_dispersion(self.sim.state(), self.actor)
    }

    pub fn can_cancel(&self, unit: UnitId) -> bool {
        movement::orders::can_cancel(self.sim.state(), self.actor, unit)
    }

    pub fn can_skip(&self, unit: UnitId) -> bool {
        movement::orders::can_skip(self.sim.state(), self.actor, unit)
    }

    pub fn can_fortify(&self, unit: UnitId) -> bool {
        movement::orders::can_fortify(self.sim.state(), self.actor, unit)
    }

    pub fn can_escort(&self, guard: UnitId, charge: UnitId) -> bool {
        movement::can_escort(self.sim.state(), self.actor, guard, charge)
    }

    pub fn spatial_queries(
        &self,
        scratch: movement::SpatialScratch,
    ) -> movement::SpatialQueries<'a> {
        movement::SpatialQueries::with_scratch(self.sim.state(), self.actor, scratch)
    }

    pub fn movement_allowance(&self, unit: UnitId) -> Option<c6_core::MovementPoints> {
        self.own_unit(unit)?;
        Some(movement::max_movement(self.sim.state(), unit))
    }

    /// Validate one intended destination without evaluating the other edges.
    pub fn can_step(&self, unit: UnitId, to: PlotId) -> bool {
        movement::prepare_step(self.sim.state(), self.actor, unit, to).is_ok()
    }

    pub fn iter_legal_step_moves(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.sim
            .state()
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor && (u.escort.is_some() || !u.movement.is_zero()))
            .into_iter()
            .flat_map(|u| {
                self.sim
                    .state()
                    .board()
                    .geometry()
                    .neighbors_raw(self.sim.state().formation_plot(u))
            })
            .filter_map(PlotId::into_option)
            .filter(move |&to| self.can_step(unit, to))
    }

    /// Resolve the visible defender, including a garrisoned city, before
    /// choosing a firing position. The caller need not be in range yet.
    pub fn visible_target(&self, mode: AttackMode, plot: PlotId) -> Option<combat::CombatTarget> {
        combat::resolve_target_on_plot(self.sim.state(), self.actor, mode, plot)
    }

    /// Plot-level military target before the weapon's domain restrictions.
    pub fn visible_field_target(&self, plot: PlotId) -> Option<combat::CombatTarget> {
        combat::field_target(self.sim.state(), self.actor, plot)
    }

    /// A single attack legality check, without computing damage forecasts.
    pub fn can_attack(&self, unit: UnitId, mode: AttackMode, plot: PlotId) -> bool {
        plot.index() < self.plot_count()
            && self.is_visible(plot)
            && combat::prepare_unit_attack(self.sim.state(), self.actor, unit, mode, plot).is_ok()
    }

    /// Enumerate the hex disk, including its center, without reading terrain or occupants.
    pub fn plots_within(
        &self,
        center: PlotId,
        radius: u32,
    ) -> impl Iterator<Item = (PlotId, u32)> + '_ {
        self.sim
            .state()
            .board()
            .geometry()
            .in_radius(center, radius)
    }

    /// Successive rings around a plot, starting with itself.
    pub fn neighborhood(&self, center: PlotId, radius: u16) -> impl Iterator<Item = PlotId> + '_ {
        self.sim
            .state()
            .board()
            .geometry()
            .neighborhood(center, radius)
    }

    pub fn ring(&self, center: PlotId, radius: u16) -> impl Iterator<Item = PlotId> + '_ {
        let g = self.sim.state().board().geometry();
        g.neighborhood(center, radius)
            .filter(move |&p| g.distance(center, p) == u32::from(radius))
    }

    /// Current maximum weapon reach, including range modifiers.
    pub fn attack_range(&self, unit: UnitId, mode: AttackMode) -> Option<u32> {
        let u = self.sim.state().units().get(unit)?;
        (u.owner == self.actor && self.rules().unit(u.kind).supports_attack_mode(mode))
            .then(|| combat::attack_range(self.sim.state(), u, mode))
    }

    /// Plot orders can be queued without movement. Immediate attack previews
    /// still require the unit to be able to fire this turn.
    pub fn ranged_orders(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.own_unit(unit).into_iter().flat_map(move |u| {
            let radius = [AttackMode::Ranged, AttackMode::Bombard]
                .into_iter()
                .filter_map(|mode| self.attack_range(unit, mode))
                .max()
                .unwrap_or(0);
            self.plots_within(u.plot, radius)
                .map(|(p, _)| p)
                .filter(move |&p| {
                    self.is_visible(p)
                        && combat::plot_order(self.sim.state(), self.actor, unit, p, false).is_ok()
                })
        })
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
        self.sim
            .state()
            .units()
            .get(unit)
            .filter(|u| u.owner == self.actor && u.attacks_remaining > 0 && !u.movement.is_zero())
            .into_iter()
            .flat_map(move |u| {
                let def = self.rules().unit(u.kind);
                [
                    AttackMode::Melee,
                    AttackMode::Ranged,
                    AttackMode::Bombard,
                    AttackMode::Theological,
                ]
                .into_iter()
                .filter(move |&mode| def.supports_attack_mode(mode))
                .flat_map(move |mode| {
                    let range = combat::attack_range(self.sim.state(), u, mode);
                    self.sim
                        .state()
                        .board()
                        .geometry()
                        .in_radius(u.plot, range)
                        .skip(usize::from(def.domain != c6_rules::Domain::Air))
                        .filter_map(move |(plot, _)| {
                            if def.domain != c6_rules::Domain::Air
                                && !self.sim.state().has_any_unit(plot)
                                && self.sim.state().board().district(plot).is_none()
                                && self.sim.state().city_at_plot(plot).is_none()
                            {
                                return None;
                            }
                            let plan = combat::prepare_unit_attack(
                                self.sim.state(),
                                self.actor,
                                unit,
                                mode,
                                plot,
                            )
                            .ok()?;
                            // Keep the full plan for damage, but the caller may
                            // only inspect support it can currently observe.
                            if !accept(&combat::AttackPlan {
                                defense: plan.defense.visible_to(self.sim.state(), self.player),
                                ..plan
                            }) {
                                return None;
                            }
                            let target_hp = match plan.target {
                                combat::CombatTarget::Unit(id) => {
                                    self.sim.state().units().get(id)?.hp
                                }
                                combat::CombatTarget::City(id) => {
                                    self.sim.state().cities().get(id)?.hp
                                }
                                combat::CombatTarget::District(id) => {
                                    self.sim.state().districts().get(id)?.hp
                                }
                                combat::CombatTarget::Location(_) => 0,
                            };
                            Some(AttackOption {
                                target: plan.target,
                                target_hp,
                                mode,
                                target_plot: plot,
                                forecast: combat::forecast_attack(self.sim.state(), plan),
                            })
                        })
                })
            })
    }

    pub fn npc_strike_bid(
        &self,
        site: combat::strikes::Site,
        target: UnitId,
    ) -> Option<CombatForecast> {
        let s = self.sim.state();
        Some(combat::strikes::forecast(
            s,
            combat::strikes::candidate(s, self.actor, site, target, true).ok()?,
        ))
    }
    pub fn iter_site_strikes(
        &self,
        site: combat::strikes::Site,
    ) -> impl Iterator<Item = UnitId> + '_ {
        combat::strikes::origin(self.sim.state(), self.actor, site)
            .into_iter()
            .flat_map(|(_, plot)| {
                self.sim
                    .state()
                    .board()
                    .geometry()
                    .in_radius(plot, 2)
                    .skip(1)
            })
            .filter(|&(plot, _)| self.is_visible(plot))
            .flat_map(|(plot, _)| self.sim.state().units_at(plot))
            .filter(move |&id| {
                combat::strikes::prepare(self.sim.state(), self.actor, site, id).is_ok()
            })
    }

    pub fn forecast_strike(
        &self,
        site: combat::strikes::Site,
        target: UnitId,
    ) -> Option<CombatForecast> {
        let plan = combat::strikes::prepare(self.sim.state(), self.actor, site, target).ok()?;
        Some(combat::strikes::forecast(self.sim.state(), plan))
    }
}

/// Public combat properties of an observed opponent. Never retain the unit
/// reference or expose its orders, current movement, or formation links.
#[derive(Clone, Copy, Debug)]
pub struct VisibleThreat {
    pub unit: VisibleUnit,
    pub barbarian: bool,
    pub npc_escort_priority: bool,
    pub reach: Option<u32>,
    pub max_movement: c6_core::MovementPoints,
}

impl PlayerView<'_> {
    pub fn visible_threat(&self, id: UnitId) -> Option<VisibleThreat> {
        let u = self.sim.state().units().get(id)?;
        if !self.is_at_war(u.owner)
            || !c6_sim::visibility::sees_unit(self.sim.state(), self.player, u)
        {
            return None;
        }
        self.threat(u)
    }

    pub fn npc_threat(&self, id: UnitId) -> Option<VisibleThreat> {
        self.visible_threat(id).or_else(|| {
            let u = c6_sim::visibility::recent_enemies(self.sim.state(), self.player)
                .find(|u| u.id == id)?;
            self.threat(&u)
        })
    }

    fn threat(&self, u: &Unit) -> Option<VisibleThreat> {
        let id = u.id;
        let def = self.rules().unit(u.kind);
        let reach = [AttackMode::Ranged, AttackMode::Bombard]
            .into_iter()
            .filter(|&m| def.supports_attack_mode(m))
            .map(|m| combat::observed_range(self.sim.state(), u, m, self.actor))
            .max();
        // Targets::PrioritizeCivilianEscorts uses the current primary layer
        // after adding unseen contacts. The civilian need not be an enemy.
        let mut stack = self.sim.state().units_at(u.plot).filter_map(|id| {
            let unit = self.sim.state().units().get(id)?;
            let d = self.rules().unit(unit.kind);
            d.on_primary_layer().then_some(d)
        });
        let npc_escort_priority = self.player.kind != PlayerKind::Major
            && match (stack.next(), stack.next()) {
                (Some(a), Some(b)) => {
                    !a.is_combat() || !b.is_combat() || stack.any(|d| !d.is_combat())
                }
                _ => false,
            };
        Some(VisibleThreat {
            npc_escort_priority,
            unit: VisibleUnit {
                formation: u.formation,
                id,
                owner: u.owner,
                kind: u.kind,
                plot: u.plot,
                hp: u.hp,
            },
            barbarian: self.sim.state().players().get(u.owner)?.kind == PlayerKind::Barbarian,
            reach,
            max_movement: movement::observed_max_movement(self.sim.state(), u, self.actor),
        })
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
        let enemy = self.sim.state().units().get(opponent)?;
        let def = self.rules().unit(enemy.kind);
        if self.sim.state().same_team(self.actor, enemy.owner)
            || !c6_sim::visibility::sees_unit(self.sim.state(), self.player, enemy)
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
        let mode = if self.rules().unit(defender.kind).religious_strength > 0 {
            if !def.flags.theological_attack
                || defender.religion.is_none()
                || enemy.religion.is_none()
                || defender.religion == enemy.religion
            {
                return None;
            }
            AttackMode::Theological
        } else {
            if !self.is_at_war(enemy.owner) {
                return None;
            }
            if def.formation == c6_rules::FormationClass::Support {
                AttackMode::Melee
            } else {
                [AttackMode::Melee, AttackMode::Bombard, AttackMode::Ranged]
                    .into_iter()
                    .find(|&m| def.supports_attack_mode(m))?
            }
        };
        Some(combat::forecast_counter(
            self.sim.state(),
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
            .filter_map(|&id| self.sim.state().districts().get(id).map(|d| d.plot))
    }

    pub fn in_defensible_district(&self, unit: UnitId) -> bool {
        self.own_unit(unit)
            .and_then(|u| self.sim.state().board().district(u.plot))
            .and_then(|id| self.sim.state().districts().get(id))
            .is_some_and(|d| self.rules().district(d.kind).defensible)
    }

    pub fn visible_allied_district_plots(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.sim
            .state()
            .living_allies(self.actor)
            .filter_map(|(id, _)| self.sim.state().players().get(id))
            .flat_map(|p| p.cities.iter())
            .filter_map(|&id| self.sim.state().cities().get(id))
            .flat_map(|c| c.districts.iter())
            .filter_map(|&id| self.sim.state().districts().get(id).map(|d| d.plot))
            .filter(|&plot| self.is_visible(plot))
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
            combat::CombatTarget::City(id) => Some(self.sim.state().cities().get(id)?.hp),
            combat::CombatTarget::District(id) => Some(self.sim.state().districts().get(id)?.hp),
            _ => None,
        }
    }

    pub fn assault_site(&self, plot: PlotId) -> Option<combat::strikes::AssaultSite> {
        combat::strikes::assault_site(self.sim.state(), self.actor, plot)
    }

    /// The NPC siege planner uses live terrain for the six stations
    /// around a known objective, even across the edge of sight.
    pub fn npc_siege_ring(&self, goal: PlotId) -> Option<[Option<(c6_rules::Domain, u8)>; 6]> {
        use c6_rules::Domain;
        if self.player.kind == PlayerKind::Major {
            return None;
        }
        self.assault_site(goal)?;
        let plots = self.neighbors(goal);
        let b = self.sim.state().board();
        Some(std::array::from_fn(|i| {
            let p = plots[i].into_option()?;
            let water = b.terrain(p).is_water();
            let mut coverage = 1 << i;
            for j in [(i + 1) % 6, (i + 5) % 6] {
                let q = plots[j];
                if q.is_some() && b.terrain(q).is_water() == water && !b.crosses_river(p, q) {
                    coverage |= 1 << j;
                }
            }
            Some((if water { Domain::Sea } else { Domain::Land }, coverage))
        }))
    }

    /// Siege status follows the same knowledge rules as assault_site.
    pub fn visible_siege(&self, plot: PlotId) -> Option<bool> {
        let combat::CombatTarget::City(_) = self.assault_site(plot)?.target else {
            return None;
        };
        let district = self.sim.state().board().district(plot)?;
        Some(combat::besieged(self.sim.state(), district))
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
        combat::strikes::projected_return(self.sim.state(), unit, plot, origin)
    }

    pub fn exerts_control(&self, unit: UnitId) -> bool {
        self.own_unit(unit)
            .is_some_and(|u| movement::exerts_control(self.sim.state(), u))
    }
}

impl PlayerView<'_> {
    /// Raw unit ratings only. Operation team estimates omit exchange
    /// modifiers, fortification, injuries and terrain.
    pub fn observed_weapon(&self, id: UnitId, method: AttackMode) -> Option<i32> {
        let u = self.sim.state().units().get(id)?;
        (u.owner == self.actor || combatant_visible(self, u))
            .then(|| combat::weapon_strength(self.sim.state(), u, method))
            .or_else(|| {
                c6_sim::visibility::recent_enemies(self.sim.state(), self.player)
                    .find(|u| u.id == id)
                    .map(|u| combat::weapon_strength(self.sim.state(), &u, method))
            })
    }

    /// Owned-unit inputs to XP2 promotion analysis. Cost is the current
    /// player cost before city discounts or military formation pricing.
    pub fn current_unit_cost(&self, id: UnitId) -> Option<i32> {
        Some(c6_sim::economy::current_unit_cost(
            self.sim.state(),
            self.actor,
            self.own_unit(id)?.kind,
        ))
    }
    pub fn unit_sight(&self, id: UnitId) -> Option<u32> {
        Some(c6_sim::visibility::sight_range(
            self.sim.state(),
            self.own_unit(id)?,
        ))
    }
    pub fn can_attack_after_moving(&self, id: UnitId) -> bool {
        self.own_unit(id)
            .is_some_and(|u| combat::can_attack_after_moving(self.sim.state(), u))
    }

    /// Strength used to evaluate local danger for an owned unit.
    pub fn influence_strength(&self, id: UnitId) -> Option<i32> {
        Some(combat::influence_strength(
            self.sim.state(),
            self.own_unit(id)?,
        ))
    }

    /// Current wall batteries in range of an owned unit. A prediction
    /// for the next attack ignores line of fire and spent shots.
    pub fn foreign_missionary(&self, p: PlotId) -> Option<UnitId> {
        let s = self.sim.state();
        self.visible_units_on(p)
            .find(|e| {
                e.owner != self.actor
                    && self.rules().unit(e.kind).class == c6_rules::UnitClass::Religious
                    && s.units()
                        .get(e.id)
                        .is_some_and(|u| u.religion != self.player.religion)
            })
            .map(|e| e.id)
    }
    pub fn threatening_batteries(&self, id: UnitId) -> impl Iterator<Item = i32> + '_ {
        self.own_unit(id)
            .into_iter()
            .flat_map(|u| {
                self.sim
                    .state()
                    .board()
                    .geometry()
                    .in_radius(u.plot, 2)
                    .skip(1)
            })
            .filter_map(|(p, _)| {
                let site = self.assault_site(p)?;
                if !site.armed {
                    return None;
                }
                // An armed specialty district appears in both the combat
                // and passive target lists. assault_site checked sight and defenses.
                let duplicate = matches!(site.target, combat::CombatTarget::District(id)
                    if self.sim.state().districts().get(id)
                        .is_some_and(|d| d.completed && !d.pillaged && self.rules().district(d.kind).specialty));
                Some(std::iter::repeat_n(
                    site.strike_strength,
                    1 + usize::from(duplicate),
                ))
            })
            .flatten()
    }

    /// Base moves in the current domain, before individual speed modifiers.
    pub fn base_moves(&self, id: UnitId) -> Option<u32> {
        self.own_unit(id)
            .map(|u| movement::base_moves(self.sim.state(), u))
    }

    pub fn own_layer_support(&self, id: UnitId) -> bool {
        let Some(u) = self.own_unit(id) else {
            return false;
        };
        let layer = self.rules().unit(u.kind).layer_mask();
        self.neighbors(u.plot)
            .into_iter()
            .filter(|p| p.is_some())
            .any(|p| {
                self.sim.state().units_at(p).any(|id| {
                    self.own_unit(id)
                        .is_some_and(|a| self.rules().unit(a.kind).layer_mask() == layer)
                })
            })
    }
}

fn combatant_visible(v: &PlayerView<'_>, u: &Unit) -> bool {
    v.is_at_war(u.owner) && c6_sim::visibility::sees_unit(v.sim.state(), v.player, u)
}

#[test]
fn war_history_exposes_only_the_observers_direction_after_contact() {
    use c6_rules::Leader;
    let mut s = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let [a, b] = [0, 1].map(PlayerId::new);
    let mut w = s.world_mut(&mut context);
    w.change_war_score_q8(a, b, 17);
    w.change_war_score_q8(b, a, -24);
    let observe = |s: &c6_sim::state::GameState, actor, other| {
        let sim = Simulator::from_snapshot(s.clone());
        PlayerView::from_simulator(&sim, actor)
            .unwrap()
            .relation(other)
            .map_or(0, |rel| rel.war_score_q8)
    };
    assert_eq!(observe(w.state(), a, b), 0);
    w.set_met(a, b);
    assert_eq!(observe(w.state(), a, b), 17);
    assert_eq!(observe(w.state(), b, a), -24);
}
