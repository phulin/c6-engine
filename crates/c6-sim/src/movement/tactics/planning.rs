//! The combat planner uses formation movement with a two-turn budget and
//! attack placement. Its discovery order is independent of MoveTo routes.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct PlannedPosition {
    pub plot: PlotId,
    /// One-based, including a possible delay after a second-turn move.
    pub turn: u32,
    pub occupant: Option<UnitId>,
}

impl SpatialQueries<'_> {
    fn plan(&mut self, u: &Unit) -> bool {
        self.invalidate_paths();
        if self.planned == Some((u.id, self.scratch.paths.generation)) {
            return true;
        }
        if self.rules.unit(u.kind).domain == Domain::Air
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

    /// Planning::Instance's available locations include the source and
    /// attackable enemies. They cannot be used as executable move paths.
    pub fn planning_reach(&mut self, unit: UnitId) -> &[Arrival] {
        let Some(u) = self.own(unit) else { return &[] };
        if !self.plan(u) {
            return &[];
        }
        let radius = self.scratch.paths.results[0].remaining.q8() / 256 * 2;
        let capacity = 1 + 3 * u64::from(radius) * u64::from(radius + 1);
        let stops = &self.scratch.paths.results;
        &stops[..stops.len().min(capacity as usize)]
    }

    /// XP2 naval camp patrols can bid on a first unrevealed destination.
    /// Expose only the ordered candidate plots, never paths or occupants.
    pub fn naval_camp_patrol(&mut self, unit: UnitId) -> Option<Vec<PlotId>> {
        let u = self.own(unit)?;
        let def = self.rules.unit(u.kind);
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
        if target.index() >= self.state.board().plot_count()
            || !self
                .state
                .players()
                .get(self.actor)
                .is_some_and(|p| p.visible.contains(target.index()))
            || !self.plan(u)
        {
            return &[];
        }
        let def = self.rules.unit(u.kind);
        let map = self.state.board().geometry();
        let melee = mode == AttackMode::Melee;
        let range = if melee {
            0
        } else {
            combat::observed_range(
                crate::World::from_parts(self.rules, self.state, self.runtime),
                u,
                mode,
                self.actor,
            )
        };
        let radius = 2 * (self.scratch.paths.results[0].remaining.q8() / 256) + range;
        if map.distance(self.state.formation_plot(u), target) > radius
            && map.distance(u.plot, target) > range
            || !def.is_combat()
            || capture && !def.can_capture_on_entry()
        {
            return &[];
        }
        let can_move_fire = combat::can_attack_after_moving(self.rules, self.state, u);
        let paths = &self.scratch.paths;
        let positions = &mut self.scratch.planned;
        positions.clear();
        for visit in &paths.visits {
            let at = visit.at;
            let (plot, delay) = if melee || capture {
                if at.plot != target || at.embarked || visit.parent == target {
                    continue;
                }
                (visit.parent, false)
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
            let Some(source) = paths.arrival(plot) else {
                continue;
            };
            if source.unit_remaining.is_none() {
                continue;
            }
            let occupant = if plot == u.plot {
                None
            } else {
                self.state.units_at(plot).find(|&id| {
                    self.state.units().get(id).is_some_and(|friend| {
                        friend.owner == self.actor
                            && self.rules.unit(friend.kind).formation == def.formation
                    })
                })
            };
            if check_occupant
                && occupant.is_some_and(|id| self.state.units().get(id).unwrap().movement.is_zero())
            {
                continue;
            }
            if !capture {
                let mut preview = *u;
                preview.plot = plot;
                preview.embarked = source.embarked;
                preview.has_moved = false;
                preview.movement = super::super::allowance_in(
                    self.rules,
                    self.state,
                    &preview,
                    plot,
                    source.embarked,
                    NavView::Observed(self.actor),
                );
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
                let approach =
                    if u.escort.is_some() && source.land_remaining.is_none() && plot != u.plot {
                        combat::Approach::Landed
                    } else {
                        combat::Approach::Projected
                    };
                if combat::prepare_attack_from(
                    crate::World::from_parts(self.rules, self.state, self.runtime),
                    self.actor,
                    &preview,
                    mode,
                    target,
                    approach,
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
            });
        }
        positions
    }
}

/// Activation-time naval melee bids on last turn's combat contacts.
/// Combat forecasts are against the tracked unit, even in a city. The
/// eventual MoveTo resolves the actual defender on entering the plot.
pub struct NavalContact {
    pub unit: UnitId,
    pub plot: PlotId,
    pub hp: i16,
    pub range: Option<u32>,
    pub escort: bool,
    pub origin: PlotId,
    pub turn: u32,
    pub strike: combat::CombatForecast,
    pub reply: combat::CombatForecast,
}

impl SpatialQueries<'_> {
    pub fn naval_contacts(&mut self, unit: UnitId, mut visit: impl FnMut(NavalContact)) {
        let Some(u) = self.own(unit) else { return };
        let Some(player) = self.state.players().get(self.actor) else {
            return;
        };
        let def = self.rules.unit(u.kind);
        if player.kind != crate::state::PlayerKind::Barbarian
            || self.actor != self.state.active_player()
            || self.next_activation
            || def.domain != Domain::Sea
            || def.range != 0
            || !def.supports_attack_mode(AttackMode::Melee)
            || !self.plan(u)
        {
            return;
        }
        // CivKnowledge::GetUnseenUnits(1, 2) uses the live position of
        // a surviving contact no farther than two hexes from its report.
        let s = self.state;
        for report in player.espionage.armies() {
            if report.age != 1
                || !s.is_at_war(self.actor, report.owner)
                || self.rules.unit(report.kind).melee == 0
            {
                continue;
            }
            let Some(enemy) = s.units().get(report.unit) else {
                continue;
            };
            let p = enemy.plot;
            if enemy.owner != report.owner
                || enemy.hp <= 0
                || player.visible.contains(p.index())
                || s.board().geometry().distance(report.plot, p) > 2
                || !(s.board().terrain(p).is_water() || s.city_at_plot(p).is_some())
            {
                continue;
            }
            let Some(mode) = [AttackMode::Melee, AttackMode::Bombard, AttackMode::Ranged]
                .into_iter()
                .find(|&m| self.rules.unit(enemy.kind).supports_attack_mode(m))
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
            let paths = &self.scratch.paths;
            let mut strike = None;
            for pos in paths
                .visits
                .iter()
                .filter(|a| a.at.plot == p && a.parent != p)
            {
                let origin = pos.parent;
                let attack = *strike.get_or_insert_with(|| {
                    combat::forecast_attack(
                        crate::World::from_parts(self.rules, s, self.runtime),
                        forecast(unit, enemy.id, AttackMode::Melee, p),
                    )
                });
                let reply = combat::forecast_counter(
                    crate::World::from_parts(self.rules, s, self.runtime),
                    forecast(enemy.id, unit, mode, origin),
                    self.actor,
                );
                let def = self.rules.unit(enemy.kind);
                let range = (def.ranged > 0 || def.bombard > 0).then_some(u32::from(def.range));
                let escort = self.state.units_at(p).any(|id| {
                    s.units().get(id).is_some_and(|other| {
                        self.rules.unit(other.kind).on_primary_layer()
                            && !self.rules.unit(other.kind).is_combat()
                    })
                });
                visit(NavalContact {
                    range,
                    escort,
                    unit: enemy.id,
                    plot: p,
                    hp: enemy.hp,
                    origin,
                    turn: pos.at.turn + 1,
                    strike: attack,
                    reply,
                });
            }
        }
    }
}

/// The search may visit more positions than the public stop limit. Keep
/// dependencies for those positions too, including blocked approaches.
pub struct ReachRevision {
    branch: u64,
    tick: u64,
    topology: u64,
    unit: Unit,
    profile: super::super::profile::UnitMoveProfile,
    footprint: Vec<PlotId>,
}
impl SpatialQueries<'_> {
    pub fn reach_revision(&mut self, id: UnitId) -> Option<ReachRevision> {
        let u = self.own(id)?;
        if self.planned != Some((id, self.scratch.paths.generation)) {
            return None;
        }
        let d = self.state.derived();
        let g = self.state.board().geometry();
        let seen = &mut self.scratch.reach_seen;
        if seen.len() != g.plot_count() {
            *seen = c6_core::BitSet::new(g.plot_count());
        } else {
            seen.clear();
        }
        let mut footprint = Vec::with_capacity(self.scratch.paths.results.len());
        for a in &self.scratch.paths.results {
            for plot in std::iter::once(a.plot).chain(g.neighbors_raw(a.plot)) {
                if plot.is_some() && seen.insert(plot.index()) {
                    footprint.push(plot);
                }
            }
        }
        Some(ReachRevision {
            branch: d.branch(),
            tick: d.tick,
            topology: self.runtime.live_map(self.rules, self.state).topology(),
            unit: *u,
            profile: super::super::profile::UnitMoveProfile::in_view(
                self.rules,
                self.state,
                u,
                NavView::Observed(self.actor),
            )?,
            footprint,
        })
    }
    pub fn reach_current(&self, last: &ReachRevision) -> bool {
        let d = self.state.derived();
        let u = &last.unit;
        d.branch() == last.branch
            && d.diplomacy <= last.tick
            && self.own(u.id) == Some(u)
            && u.escort.is_none()
            && self.runtime.live_map(self.rules, self.state).topology() == last.topology
            && last
                .footprint
                .iter()
                .all(|p| d.tile_tick[p.index()] <= last.tick)
            && super::super::profile::UnitMoveProfile::in_view(
                self.rules,
                self.state,
                u,
                NavView::Observed(self.actor),
            ) == Some(last.profile)
    }
}
impl std::fmt::Debug for ReachRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("ReachRevision")
    }
}
impl ReachRevision {
    pub fn owner(&self) -> PlayerId {
        self.unit.owner
    }
}
