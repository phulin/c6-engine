//! Player-scoped queries. A batch borrows a single immutable snapshot, so
//! cached observations cannot outlive the state that produced them.
use super::{
    Arrival, NavView,
    navigation::Navigation,
    search::{self, PathScratch},
};
use crate::{SimRuntime, combat};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, Domain};
use c6_state::{GameState, Unit};

pub struct SpatialQueries<'a> {
    rules: &'a CompiledRules,
    state: &'a GameState,
    runtime: &'a SimRuntime,
    actor: PlayerId,
    nav: Navigation,
    paths: PathScratch,
    last_path: Option<UnitId>,
    last_reach: Option<(UnitId, u32)>,
    origins: Vec<PlotId>,
    danger: Vec<u16>,
    next_activation: bool,
    attackers: Vec<u32>,
}

impl<'a> SpatialQueries<'a> {
    pub fn new(
        rules: &'a CompiledRules,
        state: &'a GameState,
        runtime: &'a SimRuntime,
        actor: PlayerId,
    ) -> Self {
        Self {
            rules,
            state,
            runtime,
            actor,
            nav: Default::default(),
            paths: Default::default(),
            last_path: None,
            last_reach: None,
            origins: Vec::new(),
            danger: Vec::new(),
            next_activation: false,
            attackers: Vec::new(),
        }
    }

    fn own(&self, id: UnitId) -> Option<&'a Unit> {
        self.state.units().get(id).filter(|u| u.owner == self.actor)
    }

    fn search(&mut self, u: &Unit, goal: Option<PlotId>, turns: Option<u32>) -> bool {
        let key = turns.map(|n| (u.id, n));
        if key.is_some() && key == self.last_reach {
            return true;
        }
        self.last_reach = None;
        self.last_path = None;
        let view = NavView::Observed(self.actor);
        let ok = match turns {
            Some(1) => search::run::<true>(
                self.rules,
                self.state,
                &mut self.nav,
                &mut self.paths,
                u,
                view,
                goal,
                turns,
                usize::MAX,
            ),
            Some(2) | None => search::run::<false>(
                self.rules,
                self.state,
                &mut self.nav,
                &mut self.paths,
                u,
                view,
                goal,
                turns,
                usize::MAX,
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

    pub fn reach(&mut self, unit: UnitId, turns: u8) -> &[Arrival] {
        let Some(u) = self.own(unit) else {
            return &[];
        };
        if !self.search(u, None, Some(turns.into())) {
            return &[];
        }
        &self.paths.results
    }
    /// Extract a stop from the last reach, frontier or route without a second
    /// search. Returns None if the stop was not part of that unit's query.
    pub fn take_path_to(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        self.own(unit)?;
        if goal.index() >= self.state.board().plot_count() {
            return None;
        }
        if self.last_reach.is_some_and(|(id, _)| id == unit) {
            if !self.paths.path_to_stop(goal) {
                return None;
            }
            self.last_reach = None;
        } else if self.last_path != Some(unit) {
            return None;
        }
        self.last_path = None;
        let i = self
            .paths
            .results
            .iter()
            .position(|a| a.plot == goal && a.can_stop)?;
        Some(&self.paths.results[..=i])
    }

    pub fn route(&mut self, unit: UnitId, goal: PlotId) -> Option<&[Arrival]> {
        let u = self.own(unit)?;
        self.search(u, Some(goal), None)
            .then_some(&self.paths.results)
    }

    /// A least-turn path through known land or water to a legal stop
    /// adjacent to an undiscovered hex. Empty if already on the frontier.
    pub fn frontier(&mut self, unit: UnitId) -> Option<&[Arrival]> {
        let u = self.own(unit)?;
        self.search(u, None, None).then_some(&self.paths.results)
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
        let Some(u) = self.own(unit) else {
            return &[];
        };
        if !self
            .state
            .players()
            .get(self.actor)
            .is_some_and(|p| p.visible.contains(target.index()))
            || !self.search(u, None, Some(turns.into()))
        {
            return &[];
        }
        let range = combat::attack_range(self.rules, self.state, u, mode);
        self.origins.clear();
        for (plot, _) in self
            .state
            .board()
            .geometry()
            .in_radius(target, range)
            .skip(1)
        {
            let mut preview = *u;
            let mut turn = 0;
            if plot != u.plot {
                let Some(a) = self.paths.arrival(plot) else {
                    continue;
                };
                preview.plot = plot;
                preview.embarked = a.embarked;
                preview.has_moved = true;
                preview.movement = a.remaining;
                turn = a.turn;
            }
            if turn == 1 {
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
            }
            let ready = |p: &Unit| {
                combat::prepare_attack_from(
                    self.rules,
                    self.state,
                    self.runtime,
                    self.actor,
                    p,
                    mode,
                    target,
                )
                .is_ok()
            };
            if ready(&preview) {
                self.origins.push(plot);
            } else if turns == 2 && turn == 0 {
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
                preview.movement =
                    super::formation_allowance(self.rules, self.state, &preview, preview.embarked);
                preview.has_moved = false;
                if ready(&preview) {
                    self.origins.push(plot);
                }
            }
        }
        &self.origins
    }

    /// Number of distinct visible hostile units and strike sites whose
    /// weapons cover each discovered plot. Counts potential firing positions,
    /// independent of whether an attackable target occupies that plot.
    pub fn danger(&mut self) -> &[u16] {
        self.coverage(false)
    }

    /// Defensive planning must include enemies who exhausted their movement
    /// during the last activation. Project a fresh allowance on observed tiles.
    pub fn next_turn_danger(&mut self) -> &[u16] {
        self.coverage(true)
    }

    /// Transfer the map to a planner that continues to use this batch for routes.
    pub fn take_next_turn_danger(&mut self) -> Vec<u16> {
        self.coverage(true);
        std::mem::take(&mut self.danger)
    }

    fn coverage(&mut self, next: bool) -> &[u16] {
        if !self.danger.is_empty() && self.next_activation == next {
            return &self.danger;
        }
        let Some(player) = self.state.players().get(self.actor) else {
            return &[];
        };
        let g = self.state.board().geometry();
        self.next_activation = next;
        self.danger.clear();
        self.attackers.clear();
        self.danger.resize(g.plot_count(), 0);
        self.attackers.resize(g.plot_count(), 0);
        let mut source = 0;
        for id in self.runtime.visible_units(&player.visible) {
            let Some(u) = self.state.units().get(id) else {
                continue;
            };
            if !self.state.is_at_war(self.actor, u.owner)
                || !crate::visibility::sees_unit(self.rules, self.state, player, u)
            {
                continue;
            }
            let mut preview = *u;
            if next {
                preview.has_moved = false;
                preview.movement =
                    super::formation_allowance(self.rules, self.state, u, u.embarked);
                preview.movement_start = preview.movement;
                preview.attacks_remaining = combat::attacks_per_turn(self.rules, self.state, u);
            }
            let u = &preview;
            let Some(mode) = [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard]
                .into_iter()
                .find(|&mode| {
                    combat::check_attack_readiness(self.rules, self.state, u, mode).is_ok()
                })
            else {
                continue;
            };
            let range = combat::attack_range(self.rules, self.state, u, mode);
            let mut moved = *u;
            moved.has_moved = true;
            let mobile = self.rules.unit(u.kind).domain != Domain::Air
                && combat::check_attack_readiness(self.rules, self.state, &moved, mode).is_ok()
                && self.search(u, None, Some(1));
            source += 1;
            let through = crate::visibility::through_features(self.rules, self.state, u);
            let melee = if mode == AttackMode::Melee {
                let Ok(member) = super::profile::Member::resolve(self.rules, self.state, u) else {
                    continue;
                };
                Some(member)
            } else {
                None
            };
            let mut scatter = |origin: PlotId, embarked: bool| {
                let mut hit = |i: usize| {
                    if self.attackers[i] != source {
                        self.attackers[i] = source;
                        self.danger[i] = self.danger[i].saturating_add(1);
                    }
                };
                if let Some(member) = melee {
                    let tile =
                        |p| super::navigation::observed_tile(self.rules, self.state, player, p);
                    let from = tile(origin);
                    for (dir, p) in g.neighbors_raw(origin).into_iter().enumerate() {
                        if p.is_some()
                            && player.discovered.contains(p.index())
                            && member.can_attack(from, tile(p), dir, embarked)
                        {
                            hit(p.index());
                        }
                    }
                } else if self.rules.unit(u.kind).domain == Domain::Air {
                    for (p, _) in g.in_radius(origin, range).skip(1) {
                        if player.discovered.contains(p.index()) {
                            hit(p.index());
                        }
                    }
                } else if !embarked {
                    crate::visibility::fire_arc(
                        self.rules, self.state, player, origin, range, through, hit,
                    );
                }
            };
            scatter(u.plot, u.embarked);
            if mobile {
                for a in &self.paths.results {
                    if a.can_stop && a.remaining > MovementPoints::ZERO {
                        scatter(a.plot, a.embarked);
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
                if !player.visible.contains(plot.index()) {
                    continue;
                }
                source += 1;
                crate::visibility::fire_arc(self.rules, self.state, player, plot, 2, false, |i| {
                    if self.attackers[i] != source {
                        self.attackers[i] = source;
                        self.danger[i] = self.danger[i].saturating_add(1);
                    }
                });
            }
        }
        &self.danger
    }
}
