//! Player-scoped queries. A batch borrows a single immutable snapshot, so
//! cached observations cannot outlive the state that produced them.
mod influence;
mod reach;
mod routing;
pub use reach::ReachPlan;
pub use routing::ObservedStop;
mod occupation;
use super::{
    Arrival, NavView,
    frontier::{Frontiers, borders_fog},
    navigation::Navigation,
    search::{self, PathScratch, Target},
};
use crate::{SimRuntime, combat};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, Domain};
use c6_state::{GameState, Unit};

/// The occupant must vacate the firing position or participate in a legal
/// swap before the attacker can fire. Recheck after every command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackPosition {
    pub plot: PlotId,
    pub next_turn: bool,
    pub occupant: Option<UnitId>,
}

/// Reusable query storage. Each new batch checks remembered terrain against
/// the current observer and rebuilds visibility, occupancy and control.
#[derive(Default)]
pub struct SpatialScratch {
    nav: Navigation,
    paths: PathScratch,
    frontiers: Frontiers,
    origins: Vec<PlotId>,
    positions: Vec<AttackPosition>,
    danger: Vec<u16>,
    attackers: Vec<u32>,
    threats: Vec<(PlayerId, UnitId)>,
    interests: Vec<(PlotId, u32)>,
}

impl std::fmt::Debug for SpatialScratch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpatialScratch").finish_non_exhaustive()
    }
}

pub struct SpatialQueries<'a> {
    rules: &'a CompiledRules,
    state: &'a GameState,
    runtime: &'a SimRuntime,
    actor: PlayerId,
    scratch: SpatialScratch,
    last_path: Option<UnitId>,
    indexed_reach: bool,
    last_reach: Option<(UnitId, u32)>,
    next_activation: bool,
    published: Option<&'a crate::Simulator>,
}

impl<'a> SpatialQueries<'a> {
    pub fn new(
        rules: &'a CompiledRules,
        state: &'a GameState,
        runtime: &'a SimRuntime,
        actor: PlayerId,
    ) -> Self {
        Self::with_scratch(rules, state, runtime, actor, SpatialScratch::default())
    }

    pub fn with_scratch(
        rules: &'a CompiledRules,
        state: &'a GameState,
        runtime: &'a SimRuntime,
        actor: PlayerId,
        mut scratch: SpatialScratch,
    ) -> Self {
        scratch.nav.clear_observations();
        scratch.frontiers.clear();
        scratch.paths.exhausted = None;
        scratch.danger.clear();
        Self {
            rules,
            state,
            runtime,
            actor,
            scratch,
            last_path: None,
            indexed_reach: false,
            last_reach: None,
            next_activation: false,
            published: None,
        }
    }

    pub fn from_simulator(
        sim: &'a crate::Simulator,
        actor: PlayerId,
        scratch: SpatialScratch,
    ) -> Self {
        let mut batch = Self::with_scratch(sim.rules(), sim.state(), sim.runtime(), actor, scratch);
        batch.published = Some(sim);
        batch
    }

    fn observe(&mut self) {
        if let Some(sim) = self.published.take() {
            self.scratch
                .nav
                .observe(self.rules, self.state, self.runtime, self.actor);
            if sim.verify_runtime {
                self.scratch
                    .nav
                    .verify(self.rules, self.state)
                    .expect("observed terrain drifted");
            }
        }
    }

    /// Return the batch's storage, optionally including a detached danger map.
    pub fn into_scratch(mut self, detached: Option<Vec<u16>>) -> SpatialScratch {
        if let Some(map) = detached {
            self.scratch.danger = map;
        }
        self.scratch
    }

    fn own(&self, id: UnitId) -> Option<&'a Unit> {
        self.state.units().get(id).filter(|u| u.owner == self.actor)
    }

    fn search(&mut self, u: &Unit, goal: Option<PlotId>, turns: Option<u32>) -> bool {
        self.search_prepared(u, goal, turns, None)
    }
    fn search_prepared(
        &mut self,
        u: &Unit,
        goal: Option<PlotId>,
        turns: Option<u32>,
        start: Option<&mut search::Start>,
    ) -> bool {
        let key = turns.map(|n| (u.id, n));
        if key.is_some() && key == self.last_reach {
            return true;
        }
        self.last_reach = None;
        self.last_path = None;
        self.observe();
        let view = NavView::Observed(self.actor);
        let ok = match turns {
            Some(1) => search::run_prepared::<true>(
                self.rules,
                self.state,
                &mut self.scratch.nav,
                &mut self.scratch.paths,
                u,
                view,
                Target::Reach(1),
                usize::MAX,
                start,
            ),
            Some(2) | None => search::run_prepared::<false>(
                self.rules,
                self.state,
                &mut self.scratch.nav,
                &mut self.scratch.paths,
                u,
                view,
                match (goal, turns) {
                    (Some(g), _) => Target::Plot(g),
                    (_, Some(n)) => Target::Reach(n),
                    _ => Target::Frontier(&mut self.scratch.frontiers),
                },
                usize::MAX,
                start,
            ),
            _ => false,
        };
        if ok {
            self.last_reach = key;
            if key.is_none() {
                self.last_path = Some(u.id);
            }
        }
        ok
    }

    /// Planning::CanReach with a nonzero radius and movesRemain=true.
    /// Spending the entire pool on a minimum move never qualifies.
    pub fn can_reach_ring_with_moves(&mut self, id: UnitId, goal: PlotId, radius: u32) -> bool {
        self.indexed_reach = false;
        let Some(u) = self.own(id) else { return false };
        let g = self.state.board().geometry();
        if goal.index() >= self.state.board().plot_count() {
            return false;
        }
        let gap = g
            .distance(self.state.formation_plot(u), goal)
            .abs_diff(radius);
        if u.movement.is_zero() || gap == 0 {
            return !u.movement.is_zero();
        }
        self.observe();
        let nav = &mut self.scratch.nav;
        if nav
            .prepare(
                self.rules,
                self.state,
                self.actor,
                NavView::Observed(self.actor),
            )
            .is_none()
            || gap.saturating_mul(nav.minimum_per_hex()) >= u.movement.q8()
        {
            return false;
        }
        self.search(u, None, Some(1))
            && self.scratch.paths.results.iter().any(|a| {
                a.can_stop
                    && a.unit_remaining.is_some_and(|mp| !mp.is_zero())
                    && g.distance(a.plot, goal) == radius
            })
    }

    /// Query the verified milestone using this observer's own movement batch.
    pub fn expedition_advance(
        &mut self,
        id: c6_core::TribeId,
    ) -> Option<c6_state::ExpeditionProgress> {
        crate::world::barbarians::raids::advance(self.rules, self.state, self.actor, id, Some(self))
    }

    /// Current position only, using the same observed control layer as reach.
    pub fn in_enemy_zone_of_control(&mut self, unit: UnitId) -> bool {
        let Some(u) = self.own(unit) else {
            return false;
        };
        let Some(profile) = super::profile::UnitMoveProfile::new(self.rules, self.state, u) else {
            return false;
        };
        self.observe();
        let nav = &mut self.scratch.nav;
        nav.prepare(
            self.rules,
            self.state,
            self.actor,
            NavView::Observed(self.actor),
        )
        .is_some()
            && nav.in_control_zone(&profile, u.plot, u.embarked)
    }

    /// Upper bound on hex displacement of any stop in reach(unit, turns).
    /// Ignores blockers. Both the joint formation and the detached landing
    /// party pay for every edge until separation, so one larger pool suffices.
    pub fn step_bound(&mut self, unit: UnitId, turns: u8) -> u32 {
        self.prepare_reach(unit, turns)
            .map_or(0, |mut plan| plan.bound())
    }

    /// Exact stop and ordinal in the last public reach, until a new path
    /// search or successful extraction. Both lookups are constant time.
    pub fn arrival(&self, plot: PlotId) -> Option<Arrival> {
        Some(self.scratch.paths.results[self.arrival_index(plot)?])
    }

    pub fn arrival_index(&self, plot: PlotId) -> Option<usize> {
        if !self.indexed_reach {
            return None;
        }
        self.scratch.paths.arrival_index(plot)
    }

    /// Whether the selected stop's path includes a legal turn-zero stop.
    /// Walking its predecessor chain does not consume the reach.
    pub fn can_begin_path(&self, plot: PlotId) -> bool {
        self.indexed_reach && self.scratch.paths.can_begin_path(plot)
    }

    pub fn reach(&mut self, unit: UnitId, turns: u8) -> &[Arrival] {
        self.indexed_reach = false;
        let Some(u) = self.own(unit) else {
            return &[];
        };
        self.open_reach(u, turns, None);
        if !self.indexed_reach {
            return &[];
        }
        &self.scratch.paths.results
    }
    fn open_reach(&mut self, u: &Unit, turns: u8, start: Option<&mut search::Start>) {
        self.indexed_reach = self.search_prepared(u, None, Some(turns.into()), start);
    }
    /// Extract a stop from the last reach, frontier or route without a second
    /// search. Returns None if the stop was not part of that unit's query.
    pub fn take_path_to(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.own(unit)?;
        if goal.index() >= self.state.board().plot_count() {
            return None;
        }
        if self.last_reach.is_some_and(|(id, _)| id == unit) {
            if !self.scratch.paths.path_to_stop(goal) {
                return None;
            }
            self.indexed_reach = false;
            self.last_reach = None;
        } else if self.last_path != Some(unit) {
            return None;
        }
        self.last_path = None;
        let i = self
            .scratch
            .paths
            .results
            .iter()
            .position(|a| a.plot == goal && a.can_stop)?;
        Some(&self.scratch.paths.results[..=i])
    }

    /// The domain check for naval staging, including city centers and
    /// functioning canals. Border, ocean access and stacking still require
    /// a route from the ship. Unexplored tiles never qualify.
    pub fn observed_naval_terrain(&self, plot: PlotId) -> bool {
        self.state.players().get(self.actor).is_some_and(|viewer| {
            plot.index() < self.state.board().plot_count()
                && viewer.discovered.contains(plot.index())
                && super::navigation::observed_tile(self.rules, self.state, viewer, plot).sea()
        })
    }

    pub fn route(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.indexed_reach = false;
        let u = self.own(unit)?;
        if self.scratch.paths.ruled_out(unit, goal) {
            return None;
        }
        self.search(u, Some(goal), None)
            .then_some(&self.scratch.paths.results)
    }

    /// Try a previous route suffix, excluding the unit's current tile.
    /// A missing goal means the nearest frontier. Reuse only if the live
    /// edges attain a lower bound for every eligible destination.
    pub fn route_with_hint(
        &mut self,
        unit: UnitId,
        goal: Option<PlotId>,
        hint: &[PlotId],
    ) -> Option<&[Arrival]> {
        self.indexed_reach = false;
        let u = self.own(unit)?;
        if goal.is_some_and(|g| self.scratch.paths.ruled_out(unit, g)) {
            return None;
        }
        if let Some(&end) = hint.last()
            && self.valid_suffix(u, goal, end, hint)
        {
            self.last_path = Some(unit);
            return Some(&self.scratch.paths.results);
        }
        match goal {
            Some(plot) => self.route(unit, plot),
            None => self.frontier(unit),
        }
    }

    fn valid_suffix(
        &mut self,
        u: &Unit,
        goal: Option<PlotId>,
        end: PlotId,
        hint: &[PlotId],
    ) -> bool {
        let geom = self.state.board().geometry();
        if end.index() >= geom.plot_count() || goal.is_some_and(|p| p != end) {
            return false;
        }
        let distance = geom.distance(self.state.formation_plot(u), end);
        if distance as usize != hint.len() {
            return false;
        }
        if goal.is_none() {
            let Some(player) = self.state.players().get(self.actor) else {
                return false;
            };
            let Some(boundary) = self.scratch.frontiers.boundary(geom, &player.discovered) else {
                return false;
            };
            if !boundary.contains(end.index())
                || boundary.iter_ones().any(|i| {
                    geom.distance(self.state.formation_plot(u), PlotId::new(i as u32)) < distance
                })
            {
                return false;
            }
        }
        self.observe();
        self.last_reach = None;
        self.last_path = None;
        search::run::<false>(
            self.rules,
            self.state,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            NavView::Observed(self.actor),
            Target::Candidate {
                end,
                path: hint,
                frontier: goal.is_none(),
            },
            usize::MAX,
        )
    }

    /// Known plots touching unexplored terrain, indexed solely by this
    /// observer's discovery bitset. This does not perform a path search.
    pub fn observed_boundary(&mut self) -> impl Iterator<Item = PlotId> + '_ {
        let g = self.state.board().geometry();
        let boundary = self
            .state
            .players()
            .get(self.actor)
            .and_then(|p| self.scratch.frontiers.boundary(g, &p.discovered));
        boundary
            .into_iter()
            .flat_map(|b| b.iter_ones())
            .map(|i| PlotId::new(i as u32))
    }

    /// A least-turn path through known land or water to a legal stop
    /// adjacent to an undiscovered hex. Empty if already on the frontier.
    pub fn frontier(&mut self, unit: UnitId) -> Option<&[Arrival]> {
        self.indexed_reach = false;
        let u = self.own(unit)?;
        let seen = &self.state.players().get(self.actor)?.discovered;
        let geom = self.state.board().geometry();
        if borders_fog(geom, seen, self.state.formation_plot(u)) {
            self.last_path = None;
            self.last_reach = None;
            return Some(&[]);
        }
        self.last_path = None;
        if self.scratch.frontiers.boundary(geom, seen).is_none() {
            self.last_reach = None;
            return None;
        }
        // Dial pops the same turn-zero stops in remaining-MP and insertion
        // order. Keep the completed reach available for the caller's fallback.
        if self.search(u, None, Some(1))
            && let Some(boundary) = self.scratch.frontiers.boundary(geom, seen)
            && let Some(a) = self
                .scratch
                .paths
                .results
                .iter()
                .find(|a| boundary.contains(a.plot.index()))
            && self.scratch.paths.path_to_stop(a.plot)
        {
            self.last_reach = None;
            self.last_path = Some(unit);
            return Some(&self.scratch.paths.results);
        }
        let reach = self.last_reach;
        let generation = self.scratch.paths.generation;
        if self.search(u, None, None) {
            return Some(&self.scratch.paths.results);
        }
        if self.scratch.paths.generation == generation {
            // A disconnected start was rejected before touching the queue.
            self.last_reach = reach;
        }
        None
    }

    /// Intersect the target's range disk with the movement labels. Includes
    /// the current plot, and permits a fresh attack next turn after stopping.
    pub fn attack_origins(
        &mut self,
        unit: UnitId,
        mode: AttackMode,
        target: PlotId,
        turns: u8,
    ) -> &[PlotId] {
        self.collect_positions(unit, mode, target, turns, false);
        &self.scratch.origins
    }

    pub fn attack_positions(
        &mut self,
        unit: UnitId,
        mode: AttackMode,
        target: PlotId,
    ) -> &[AttackPosition] {
        self.collect_positions(unit, mode, target, 2, true);
        &self.scratch.positions
    }

    /// Preview a stop, a reciprocal swap, or a transit tile whose occupant
    /// would first have to vacate. Both combat and occupation use this view.
    fn preview_position(
        &self,
        u: &Unit,
        plot: PlotId,
        swaps: bool,
    ) -> Option<(Unit, u32, Option<UnitId>)> {
        let mut preview = *u;
        let mut turn = 0;
        let mut occupant = None;
        if plot != u.plot {
            preview.plot = plot;
            preview.has_moved = true;
            if let Some(a) = self.scratch.paths.arrival(plot) {
                preview.embarked = a.embarked;
                preview.movement = a.unit_remaining?;
                turn = a.turn;
            } else if swaps {
                // An assignment can vacate one blocker, including a unit
                // occupying the slot of a moving escort. A second group
                // would still prevent stopping after the first leaves.
                let mut blockers = self.runtime.units_at(plot).filter(|&other| {
                    self.own(other).is_some_and(|b| {
                        self.state.escort_group(u.id).members().any(|id| {
                            self.own(id).is_some_and(|a| {
                                self.rules.unit(b.kind).stack_bit()
                                    == self.rules.unit(a.kind).stack_bit()
                            })
                        })
                    })
                });
                let other = blockers.next()?;
                if self.own(other)?.movement.is_zero()
                    || blockers.any(|id| !self.state.escort_group(other).members().any(|m| m == id))
                {
                    return None;
                }
                occupant = Some(other);
                if let Ok([step, _]) = super::prepare_swap(
                    self.rules,
                    self.state,
                    self.runtime,
                    self.actor,
                    u.id,
                    other,
                ) {
                    preview.embarked = step.next_embarked;
                    preview.movement = if step.triggers_zoc || step.cost >= u.movement {
                        MovementPoints::ZERO
                    } else {
                        u.movement.spend(step.cost)
                    };
                } else if let Some(a) = self.scratch.paths.transit(plot) {
                    preview.embarked = a.embarked;
                    preview.movement = a.unit_remaining?;
                    turn = a.turn;
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }
        Some((preview, turn, occupant))
    }

    fn collect_positions(
        &mut self,
        unit: UnitId,
        mode: AttackMode,
        target: PlotId,
        turns: u8,
        swaps: bool,
    ) {
        self.indexed_reach = false;
        self.scratch.origins.clear();
        self.scratch.positions.clear();
        if target.index() >= self.state.board().plot_count() {
            return;
        }
        let Some(u) = self.own(unit) else {
            return;
        };
        if !self
            .state
            .players()
            .get(self.actor)
            .is_some_and(|p| p.visible.contains(target.index()))
            || !self.search(u, None, Some(turns.into()))
        {
            return;
        }
        let reach = combat::Reach::new(self.rules, self.state, u, mode);
        for (plot, _) in self
            .state
            .board()
            .geometry()
            .in_radius(target, reach.maximum())
            .skip(1)
        {
            let Some((mut preview, turn, occupant)) = self.preview_position(u, plot, swaps) else {
                continue;
            };
            if turn == 1 {
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
            }
            let parked = u.escort.is_some()
                && plot != u.plot
                && self
                    .scratch
                    .paths
                    .arrival(plot)
                    .or_else(|| self.scratch.paths.transit(plot))
                    .is_some_and(|a| a.land_remaining.is_none());
            let ready = |p: &Unit| {
                combat::prepare_attack_from(
                    self.rules,
                    self.state,
                    self.runtime,
                    self.actor,
                    p,
                    mode,
                    target,
                    if parked {
                        combat::Approach::Landed
                    } else {
                        combat::Approach::Formation
                    },
                )
                .is_ok()
            };
            if ready(&preview) {
                self.scratch.positions.push(AttackPosition {
                    plot,
                    next_turn: turn == 1,
                    occupant,
                });
                self.scratch.origins.push(plot);
            } else if turns == 2 && turn == 0 {
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
                preview.movement = super::allowance(
                    self.rules,
                    self.state,
                    &preview,
                    preview.plot,
                    preview.embarked,
                );
                preview.has_moved = false;
                if ready(&preview) {
                    self.scratch.positions.push(AttackPosition {
                        plot,
                        next_turn: true,
                        occupant,
                    });
                    self.scratch.origins.push(plot);
                }
            }
        }
    }

    /// Number of distinct visible hostile units and strike sites whose
    /// weapons cover each discovered plot. Counts potential firing positions,
    /// independent of whether an attackable target occupies that plot.
    pub fn danger(&mut self) -> &[u16] {
        self.coverage(false, None)
    }

    /// Defensive planning must include enemies who exhausted their movement
    /// during the last activation. Project a fresh allowance on observed tiles.
    pub fn next_turn_danger(&mut self) -> &[u16] {
        self.coverage(true, None)
    }

    /// Transfer the map to a planner that continues to use this batch for routes.
    pub fn take_next_turn_danger(&mut self) -> Vec<u16> {
        self.coverage(true, None);
        std::mem::take(&mut self.scratch.danger)
    }

    /// Exact danger on the origin and current-turn stops of each own unit
    /// with movement left. Other cells are unspecified. Detaching the map
    /// keeps a restricted query from satisfying a later global request.
    pub fn take_movement_danger(&mut self) -> Vec<u16> {
        self.take_movement_danger_for(|_| true)
    }

    /// Limit the guarantee to moving units whose stops the planner will read.
    pub fn take_movement_danger_for(&mut self, include: impl Fn(&Unit) -> bool) -> Vec<u16> {
        self.coverage(true, Some(&include));
        std::mem::take(&mut self.scratch.danger)
    }

    fn threat_origins(&mut self, u: &Unit, next: bool) -> bool {
        self.indexed_reach = false;
        self.last_reach = None;
        self.last_path = None;
        self.observe();
        // A projected activation already has its restored formation
        // balance. Re-reading the live escorts would reapply last turn's
        // expenses, attack lock and embarkation exit cost.
        let mut fresh = next.then(|| search::Start::restored(self.rules, self.state, *u));
        search::run_prepared::<true>(
            self.rules,
            self.state,
            &mut self.scratch.nav,
            &mut self.scratch.paths,
            u,
            NavView::Observed(self.actor),
            Target::AttackReach,
            usize::MAX,
            fresh.as_mut(),
        )
    }

    fn coverage(&mut self, next: bool, local: Option<&dyn Fn(&Unit) -> bool>) -> &[u16] {
        self.indexed_reach = false;
        if !self.scratch.danger.is_empty() && self.next_activation == next {
            return &self.scratch.danger;
        }
        let Some(player) = self.state.players().get(self.actor) else {
            return &[];
        };
        let g = self.state.board().geometry();
        self.next_activation = next;
        self.scratch.danger.clear();
        self.scratch.attackers.clear();
        self.scratch.danger.resize(g.plot_count(), 0);
        self.scratch.attackers.resize(g.plot_count(), 0);
        let mut source = 0;
        // Danger adds distinct attackers, so grouping by owner preserves the
        // result and materializes each hostile occupancy/ZoC layer once.
        self.scratch.threats.clear();
        for (u, _) in
            crate::visibility::observed_units(self.rules, self.state, self.runtime, player)
        {
            if self.state.is_at_war(self.actor, u.owner) {
                self.scratch.threats.push((u.owner, u.id));
            }
        }
        let minimum = if let Some(include) = local {
            self.observe();
            let nav = &mut self.scratch.nav;
            let cost = nav.direct_minimum(self.actor);
            if let Some(cost) = cost {
                self.scratch.interests.clear();
                self.scratch
                    .interests
                    .extend(player.units.iter().filter_map(|&id| {
                        let u = self.state.units().get(id)?;
                        if u.movement.is_zero() || !include(u) {
                            return None;
                        }
                        // The first step of a fresh activation can exhaust the pool.
                        Some((
                            u.plot,
                            nav.step_bound(g, u.plot, u.movement.q8(), cost).max(1),
                        ))
                    }));
            }
            cost
        } else {
            None
        };
        let relevant = |scratch: &SpatialScratch, origin: PlotId, range: u32, movement: u32| {
            minimum.is_none_or(|cost| {
                // A threat must retain positive movement after its last step.
                let moves = scratch
                    .nav
                    .step_bound(g, origin, movement.saturating_sub(1), cost);
                let radius = range.saturating_add(moves);
                scratch
                    .interests
                    .iter()
                    .any(|&(p, steps)| g.distance(origin, p) <= radius.saturating_add(steps))
            })
        };
        self.scratch
            .threats
            .sort_unstable_by_key(|&(owner, _)| owner);
        for i in 0..self.scratch.threats.len() {
            let (_, id) = self.scratch.threats[i];
            let Some(u) = self.state.units().get(id) else {
                continue;
            };
            let mut preview = *u;
            preview.plot = combat::air::position(self.rules, self.state, u);
            if next {
                preview.has_moved = false;
                preview.movement =
                    super::formation_allowance(self.rules, self.state, u, u.embarked);
                preview.movement_start = preview.movement;
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
            }
            let formation_mp = preview.movement;
            if next && preview.escort.is_some() {
                preview.movement = super::allowance(self.rules, self.state, u, u.plot, u.embarked);
            }
            let u = &preview;
            source += 1;
            // Dual-weapon units contribute once to the union of their arcs.
            for mode in [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard]
                .into_iter()
                .filter(|&mode| {
                    combat::check_attack_readiness(self.rules, self.state, u, mode).is_ok()
                })
            {
                let reach = combat::Reach::new(self.rules, self.state, u, mode);
                let mut moved = *u;
                moved.has_moved = true;
                let can_move = self.rules.unit(u.kind).domain != Domain::Air
                    && combat::check_attack_readiness(self.rules, self.state, &moved, mode).is_ok();
                if !relevant(
                    &self.scratch,
                    u.plot,
                    reach.maximum(),
                    if can_move {
                        u.movement.max(formation_mp).q8()
                    } else {
                        0
                    },
                ) {
                    continue;
                }
                let mobile = can_move && self.threat_origins(u, next);
                let through = crate::visibility::through_features(self.rules, self.state, u);
                let melee = if mode == AttackMode::Melee {
                    let Some(member) = super::profile::Melee::new(self.rules, self.state, u) else {
                        continue;
                    };
                    Some(member)
                } else {
                    None
                };
                let mut scatter = |origin: PlotId, embarked: bool, parked: bool| {
                    let range = reach.at(
                        self.rules,
                        self.state,
                        self.runtime,
                        u,
                        origin,
                        Some(self.actor),
                    );
                    let mut hit = |i: usize| {
                        if self.scratch.attackers[i] != source {
                            self.scratch.attackers[i] = source;
                            self.scratch.danger[i] = self.scratch.danger[i].saturating_add(1);
                        }
                    };
                    if let Some(member) = &melee {
                        let tile = |p| {
                            if mobile {
                                self.scratch.nav.tile(p)
                            } else {
                                super::navigation::observed_tile(self.rules, self.state, player, p)
                            }
                        };
                        let from = tile(origin);
                        for (dir, p) in g.neighbors_raw(origin).into_iter().enumerate() {
                            if p.is_some()
                                && player.discovered.contains(p.index())
                                && member.can_attack(
                                    if mobile {
                                        self.scratch.nav.edge(origin, p, dir)
                                    } else {
                                        super::navigation::attack_edge(
                                            self.rules, self.state, player, u.owner, from, p, dir,
                                        )
                                    },
                                    embarked,
                                    parked,
                                )
                            {
                                hit(p.index());
                            }
                        }
                    } else if embarked && !self.rules.unit(u.kind).flags.fights_embarked {
                        return;
                    } else if self.rules.unit(u.kind).domain == Domain::Air || range > 2 {
                        // An aircraft can strike directly below its patrol.
                        let skip = usize::from(self.rules.unit(u.kind).domain != Domain::Air);
                        for (p, _) in g.in_radius(origin, range).skip(skip) {
                            if player.discovered.contains(p.index()) {
                                hit(p.index());
                            }
                        }
                    } else {
                        crate::visibility::fire_arc(
                            self.rules, self.state, player, origin, range, through, hit,
                        );
                    }
                };
                scatter(u.plot, u.embarked, false);
                if mobile {
                    for a in &self.scratch.paths.results {
                        if a.can_stop && a.unit_remaining.is_some_and(|m| !m.is_zero()) {
                            scatter(a.plot, a.embarked, a.land_remaining.is_none());
                        }
                    }
                }
            }
        }
        use combat::strikes::{Site, origin_for};
        for (id, city) in self.state.cities().iter() {
            if !self.state.is_at_war(self.actor, city.owner) {
                continue;
            }
            let sites = std::iter::once(Site::City(id))
                .chain(city.districts.iter().copied().map(Site::District));
            for site in sites {
                let Some((_, plot)) = origin_for(self.rules, self.state, city.owner, site, next)
                else {
                    continue;
                };
                if !player.visible.contains(plot.index()) || !relevant(&self.scratch, plot, 2, 0) {
                    continue;
                }
                source += 1;
                crate::visibility::fire_arc(self.rules, self.state, player, plot, 2, false, |i| {
                    if self.scratch.attackers[i] != source {
                        self.scratch.attackers[i] = source;
                        self.scratch.danger[i] = self.scratch.danger[i].saturating_add(1);
                    }
                });
            }
        }
        &self.scratch.danger
    }
}

impl SpatialQueries<'_> {
    /// Nearest revealed deployment location around a friendly center.
    /// The current tile can win, unlike a forced displacement.
    pub fn alternate_by_city(
        &mut self,
        unit: UnitId,
        city: c6_core::CityId,
        range: u16,
    ) -> Option<PlotId> {
        let u = self.own(unit)?;
        let center = self
            .state
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?
            .plot;
        let player = self.state.players().get(self.actor)?;
        let profile = super::profile::UnitMoveProfile::new(self.rules, self.state, u)?;
        self.observe();
        let nav = &mut self.scratch.nav;
        nav.prepare(
            self.rules,
            self.state,
            self.actor,
            NavView::Observed(self.actor),
        )?;
        let valid = |p: PlotId| {
            player.discovered.contains(p.index())
                && (u.plot == p || nav.passable(&profile, p) && !nav.conflict(&profile, p))
        };
        if valid(center) {
            return Some(center);
        }
        let b = self.state.board();
        let area = crate::lifecycle::settlement::landmass(b, center, Some(player));
        super::placement::ranked(
            b.geometry(),
            center,
            range.into(),
            |p| area.contains(p.index()),
            valid,
        )
    }
}
