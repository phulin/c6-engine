//! The combat planner uses formation movement with a two-turn budget and
//! attack placement. Its discovery order is independent of MoveTo routes.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct PlannedPosition {
    pub plot: PlotId,
    /// One-based, including a possible delay after a second-turn move.
    pub turn: u32,
    pub occupant: Option<UnitId>,
    /// Placement can veto the bid after the tactical damage forecast.
    pub blocked: bool,
}

impl SpatialQueries<'_> {
    fn plan(&mut self, u: &Unit) -> bool {
        self.invalidate_paths();
        if self.planned == Some((u.id, self.scratch.paths.generation)) {
            return true;
        }
        if self.state.rules().unit(u.kind).domain == Domain::Air
            || !self.run::<false>(
                u,
                Target::Order {
                    goal: None,
                    policy: search::RoutePolicy::PLAN,
                    avoid: None,
                },
                None,
            )
        {
            return false;
        }
        self.planned = Some((u.id, self.scratch.paths.generation));
        true
    }

    /// SetupTargets uses the unit's own maximum moves and weapon range.
    /// Roads and portals can extend the path search beyond this radius.
    pub fn planning_radius(&self, unit: UnitId, turns: u8) -> u32 {
        let Some(u) = self.own(unit) else { return 0 };
        let def = self.state.rules().unit(u.kind);
        let range = [AttackMode::Ranged, AttackMode::Bombard]
            .into_iter()
            .find(|&mode| def.supports_attack_mode(mode))
            .map_or(0, |mode| {
                combat::observed_range(self.state, u, mode, self.actor)
            });
        let moves = crate::movement::individual_movement(self.state, u).q8() / 256;
        moves * u32::from(turns) + range
    }

    /// Planning::Instance's available locations include the source and
    /// attackable enemies. They cannot be used as executable move paths.
    pub fn planning_reach(&mut self, unit: UnitId) -> &[Arrival] {
        let Some(u) = self.own(unit) else { return &[] };
        if !self.plan(u) {
            return &[];
        }
        let radius = crate::movement::individual_movement(self.state, u).q8() / 256 * 2;
        let capacity = 1 + 3 * u64::from(radius) * u64::from(radius + 1);
        let stops = &self.scratch.paths.results;
        &stops[..stops.len().min(capacity as usize)]
    }

    /// XP2 naval camp patrols can bid on a first unrevealed destination.
    /// Expose only the ordered candidate plots, never paths or occupants.
    pub fn naval_camp_patrol(&mut self, unit: UnitId) -> Option<Vec<PlotId>> {
        let u = self.own(unit)?;
        let def = self.state.rules().unit(u.kind);
        let tribe = self.state.tribes().get(u.tribe?.index())?;
        if self.state.players().get(self.actor)?.kind != crate::state::PlayerKind::Barbarian
            || self.actor != self.state.active_player()
            || self.next_activation
            || def.domain != Domain::Sea
            || !def.is_combat()
            || u.movement.is_zero()
            || !tribe.alive
            || tribe.scout == unit
            || tribe.camp == u.plot
            || tribe
                .expedition
                .as_ref()
                .is_some_and(|e| e.members.contains(&unit))
        {
            return None;
        }
        if !self.run::<false>(
            u,
            Target::Order {
                goal: None,
                policy: search::RoutePolicy::PATROL,
                avoid: None,
            },
            None,
        ) {
            return None;
        }
        let map = self.state.board().geometry();
        Some(
            self.scratch
                .paths
                .results
                .iter()
                .filter(|a| {
                    a.turn == 0 && a.plot != u.plot && map.distance(tribe.camp, a.plot) <= 5
                })
                .map(|a| a.plot)
                .collect(),
        )
    }

    pub fn planner_can_reach(
        &mut self,
        unit: UnitId,
        goal: PlotId,
        turns: u32,
        distance: u32,
        needs_moves: bool,
    ) -> bool {
        if goal.index() >= self.state.board().plot_count() {
            return false;
        }
        let g = self.state.board().geometry();
        self.planning_reach(unit).iter().any(|a| {
            a.turn < turns
                && (distance == 0 || a.can_stop)
                && (!needs_moves || !a.remaining.is_zero())
                && g.distance(a.plot, goal) == distance
        })
    }

    /// Civilian captures reserve the incoming edge's parent even for an
    /// archer. Military attacks reserve that parent only for melee.
    pub fn planned_positions(
        &mut self,
        unit: UnitId,
        mode: AttackMode,
        target: PlotId,
        capture: bool,
    ) -> &[PlannedPosition] {
        self.plan_attack_positions(unit, mode, target, capture, true)
    }

    /// Activation-time attack plots precede assignment. A stationary
    /// friendly blocker can be removed before the team submits its bids.
    pub fn candidate_positions(
        &mut self,
        unit: UnitId,
        mode: AttackMode,
        target: PlotId,
        capture: bool,
    ) -> &[PlannedPosition] {
        self.plan_attack_positions(unit, mode, target, capture, false)
    }

    fn plan_attack_positions(
        &mut self,
        unit: UnitId,
        mode: AttackMode,
        target: PlotId,
        capture: bool,
        check_occupant: bool,
    ) -> &[PlannedPosition] {
        let Some(u) = self.own(unit) else { return &[] };
        let Some(player) = self.state.players().get(self.actor) else {
            return &[];
        };
        if target.index() >= self.state.board().plot_count() {
            return &[];
        }
        let fog = !player.visible.contains(target.index());
        if fog
            && (check_occupant
                || self.next_activation
                || self.actor != self.state.active_player()
                || combat::strikes::assault_site(self.state, self.actor, target).is_none()
                    && !crate::visibility::recent_enemies(self.state, player)
                        .any(|u| u.plot == target))
            || !self.plan(u)
        {
            return &[];
        }
        let def = self.state.rules().unit(u.kind);
        let map = self.state.board().geometry();
        let melee = mode == AttackMode::Melee;
        let range = if melee {
            0
        } else {
            combat::observed_range(self.state, u, mode, self.actor)
        };
        if map.distance(u.plot, target) > self.planning_radius(unit, 2)
            || !def.is_combat()
            || capture && !def.can_capture_on_entry()
        {
            return &[];
        }
        // Planning sees an isolated support unit as a military target.
        // The actual range request checks the live defender again.
        let support = !check_occupant
            && !melee
            && matches!(
                combat::resolve_target_on_plot(self.state,self.actor,AttackMode::Melee,target),
                Some(combat::CombatTarget::Unit(id)) if self.state.units().get(id).is_some_and(|e|
                    self.state.rules().unit(e.kind).formation == c6_rules::FormationClass::Support)
            );
        let can_move_fire = combat::can_attack_after_moving(self.state, u);
        let paths = &self.scratch.paths;
        let positions = &mut self.scratch.planned;
        positions.clear();
        let empty_layer = melee
            && !capture
            && !self.state.units_at(target).any(|id| {
                self.state.units().get(id).is_some_and(|other| {
                    other.owner != self.actor
                        && self.state.rules().unit(other.kind).on_primary_layer()
                })
            });
        for visit in &paths.visits {
            let at = visit.at;
            let (plot, delay) = if melee || capture {
                if at.embarked {
                    continue;
                }
                if at.plot == target && visit.parent != target {
                    (visit.parent, false)
                } else if empty_layer
                    && map.distance(at.plot, target) == 1
                    && (at.plot == u.plot || at.remaining.is_zero())
                {
                    (at.plot, at.plot != u.plot)
                } else {
                    continue;
                }
            } else {
                if !visit.first
                    || visit.defended
                    || at.plot == target
                    || at.embarked
                    || map.distance(at.plot, target) > range
                {
                    continue;
                }
                (
                    at.plot,
                    at.remaining.is_zero() || at.plot != u.plot && !can_move_fire,
                )
            };
            if positions.iter().any(|p| p.plot == plot) {
                continue;
            }
            let Some(source) = paths.arrival(plot) else {
                continue;
            };
            if source.unit_remaining.is_none() {
                continue;
            }
            let blocked = !check_occupant
                && player.kind != crate::state::PlayerKind::Major
                && plot != u.plot
                && self.state.units_at(plot).any(|id| {
                    self.state.units().get(id).is_some_and(|other| {
                        other.owner != self.actor
                            && self.state.rules().unit(other.kind).formation == def.formation
                    })
                });
            if !melee
                && !capture
                && (support || range > 2)
                && !crate::visibility::clear_shot(self.state, player, plot, target, Some(u))
            {
                continue;
            }
            let occupant = if plot == u.plot {
                None
            } else {
                self.state.units_at(plot).find(|&id| {
                    self.state.units().get(id).is_some_and(|friend| {
                        friend.owner == self.actor
                            && self.state.rules().unit(friend.kind).formation == def.formation
                    })
                })
            };
            if check_occupant
                && occupant.is_some_and(|id| self.state.units().get(id).unwrap().movement.is_zero())
            {
                continue;
            }
            if fog && !capture {
                if map.distance(plot, target) > 1 {
                    let mut seen = false;
                    crate::visibility::projected_sight(self.state, self.actor, u.id, plot, |p| {
                        seen |= p == target
                    });
                    if !seen {
                        continue;
                    }
                }
            } else if !capture && !support {
                let mut preview = *u;
                preview.plot = plot;
                preview.embarked = source.embarked;
                preview.has_moved = false;
                preview.movement = super::super::allowance_in(
                    self.state,
                    &preview,
                    plot,
                    source.embarked,
                    NavView::Observed(self.actor),
                );
                preview.attacks_remaining = combat::attacks_per_turn(self.state, u);
                let approach =
                    if u.escort.is_some() && source.land_remaining.is_none() && plot != u.plot {
                        combat::Approach::Landed
                    } else {
                        combat::Approach::Projected
                    };
                if combat::prepare_attack_from(
                    self.state, self.actor, &preview, mode, target, approach,
                )
                .is_err()
                {
                    continue;
                }
            }
            positions.push(PlannedPosition {
                plot,
                turn: at.turn + 1 + u32::from(delay),
                occupant,
                blocked,
            });
            // XP2 keeps the first six distinct origins per target in child visit order.
            if positions.len() == 6 {
                break;
            }
        }
        positions
    }
}

/// Activation-time combat bids on last turn's combat contacts.
/// Combat forecasts are against the tracked unit, even in a city. The
/// eventual MoveTo resolves the actual defender on entering the plot.
pub struct Pursuit {
    pub mode: AttackMode,
    pub unit: UnitId,
    pub plot: PlotId,
    pub hp: i16,
    pub origin: PlotId,
    pub turn: u32,
    pub strike: combat::CombatForecast,
    pub reply: combat::CombatForecast,
}

impl SpatialQueries<'_> {
    pub fn pursuit_attacks(&mut self, unit: UnitId, mut visit: impl FnMut(Pursuit)) {
        let Some(u) = self.own(unit) else { return };
        let Some(player) = self.state.players().get(self.actor) else {
            return;
        };
        let def = self.state.rules().unit(u.kind);
        if player.kind == crate::state::PlayerKind::Major
            || self.next_activation
            || !def.is_combat()
        {
            return;
        }
        let s = self.state;
        let rules = self.state.rules();
        let actor = self.actor;
        let world = s;
        for enemy in crate::visibility::recent_enemies(s, player) {
            let p = enemy.plot;
            let target = rules.unit(enemy.kind);
            if target.melee == 0 {
                continue;
            }
            let Some(weapon) = [AttackMode::Bombard, AttackMode::Ranged, AttackMode::Melee]
                .into_iter()
                .find(|&m| def.supports_attack_mode(m))
            else {
                continue;
            };
            if weapon == AttackMode::Melee
                && match def.domain {
                    Domain::Sea => !s.board().terrain(p).is_water() && s.city_at_plot(p).is_none(),
                    Domain::Land => s.board().terrain(p).is_water(),
                    Domain::Air => true,
                }
            {
                continue;
            }
            let Some(mode) = [AttackMode::Melee, AttackMode::Bombard, AttackMode::Ranged]
                .into_iter()
                .find(|&m| self.state.rules().unit(enemy.kind).supports_attack_mode(m))
            else {
                continue;
            };
            let forecast = |attacker, defender, mode, target_plot| combat::AttackPlan {
                attacker,
                target: combat::CombatTarget::Unit(defender),
                mode,
                target_plot,
                priority: false,
                defense: Default::default(),
            };
            let mut strike = None;
            for pos in self.candidate_positions(unit, weapon, p, false) {
                let origin = pos.plot;
                let attack = *strike.get_or_insert_with(|| {
                    combat::forecast_attack(world, forecast(unit, enemy.id, weapon, p))
                });
                let reply =
                    combat::forecast_counter(world, forecast(enemy.id, unit, mode, origin), actor);
                visit(Pursuit {
                    mode: weapon,
                    unit: enemy.id,
                    plot: p,
                    hp: enemy.hp,
                    origin,
                    turn: pos.turn,
                    strike: attack,
                    reply,
                });
            }
        }
    }
}
