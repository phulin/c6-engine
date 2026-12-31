use super::*;
impl SpatialQueries<'_> {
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

    pub(super) fn threat_origins(&mut self, u: &Unit, next: bool, target: Target<'_>) -> bool {
        // A projected activation already has its restored formation
        // balance. Re-reading the live escorts would reapply last turn's
        // expenses and attack lock.
        if !next {
            return self.run::<true>(u, target, None);
        }
        let Some(mut fresh) = search::Start::restored(
            self.state.rules(),
            self.state,
            u,
            NavView::Observed(self.actor),
            Some(u.movement),
        ) else {
            return false;
        };
        self.run::<true>(u, target, Some(&mut fresh))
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
        let view = NavView::Observed(self.actor);
        let mut source = 0;
        // Danger adds distinct attackers, so grouping by owner preserves the
        // result and materializes each hostile occupancy/ZoC layer once.
        self.scratch.threats.clear();
        for (u, _) in crate::visibility::observed_units(
            crate::World::from_parts(self.state, self.runtime),
            player,
        ) {
            if self.state.is_at_war(self.actor, u.owner) {
                self.scratch.threats.push((u.owner, u.id));
            }
        }
        let minimum = if let Some(include) = local {
            let nav = self.scratch.nav.view(
                self.state.rules(),
                self.state,
                self.runtime,
                self.actor,
                view,
            );
            let nav = nav.expect("observing player");
            let cost = nav.direct_minimum();
            if let Some(cost) = cost {
                self.scratch.interests.clear();
                self.scratch
                    .interests
                    .extend(player.units.iter().filter_map(|&id| {
                        let u = self.state.units().get(id)?;
                        if !include(u) {
                            return None;
                        }
                        let cursor =
                            super::super::formation_cursor(self.state.rules(), self.state, *u)
                                .ok()?;
                        if cursor.movement.is_zero() {
                            return None;
                        }
                        // The first step of a fresh activation can exhaust the pool.
                        Some((
                            cursor.plot,
                            nav.step_bound(g, cursor.plot, cursor.movement.q8(), cost)
                                .max(1),
                        ))
                    }));
            }
            cost
        } else {
            None
        };
        let (r, s, rt, actor) = (self.state.rules(), self.state, self.runtime, self.actor);
        let relevant = |scratch: &SpatialScratch, origin: PlotId, range: u32, movement: u32| {
            minimum.is_none_or(|cost| {
                // A threat must retain positive movement after its last step.
                let moves = scratch
                    .nav
                    .view(r, s, rt, actor, view)
                    .expect("observing player")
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
            if next {
                preview.has_moved = false;
                preview.movement = crate::movement::observed_max_movement(
                    self.state.rules(),
                    self.state,
                    u,
                    actor,
                );
                preview.movement_start = preview.movement;
                preview.attacks_remaining =
                    combat::attacks_per_turn(self.state.rules(), self.state, u);
            }
            let formation_mp = preview.movement;
            if next && preview.escort.is_some() {
                preview.movement = crate::movement::allowance_in(
                    self.state.rules(),
                    self.state,
                    u,
                    u.plot,
                    u.embarked,
                    view,
                );
            }
            let u = &preview;
            source += 1;
            // Dual-weapon units contribute once to the union of their arcs.
            for mode in [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard]
                .into_iter()
                .filter(|&mode| combat::check_action(self.state.rules(), u, mode).is_ok())
            {
                let reach = combat::Reach::new(self.state.rules(), self.state, u, mode);
                // Setup depends on the balance and bonuses at each stop.
                // Even a gun that cannot fire here can move under command.
                let can_move = self.state.rules().unit(u.kind).domain != Domain::Air;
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
                let mobile = can_move && self.threat_origins(u, next, Target::AttackReach);
                let through =
                    crate::visibility::through_features(self.state.rules(), self.state, u);
                let melee = if mode == AttackMode::Melee {
                    let Some(member) = crate::movement::profile::Melee::in_view(
                        self.state.rules(),
                        self.state,
                        u,
                        view,
                    ) else {
                        continue;
                    };
                    Some(member)
                } else {
                    None
                };
                let nav = self.scratch.nav.view(
                    self.state.rules(),
                    self.state,
                    self.runtime,
                    u.owner,
                    view,
                );
                let nav = nav.expect("observing player");
                let mut scatter = |origin: PlotId,
                                   embarked: bool,
                                   parked: bool,
                                   movement: MovementPoints| {
                    let at = Unit {
                        plot: origin,
                        embarked,
                        movement,
                        ..*u
                    };
                    if !combat::ready_at(self.state.rules(), self.state, &at, mode, view) {
                        return;
                    }
                    let range = reach.at(
                        crate::World::from_parts(self.state, self.runtime),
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
                        let from = nav.tile(origin);
                        for (dir, p) in g.neighbors_raw(origin).into_iter().enumerate() {
                            if p.is_some()
                                && player.discovered.contains(p.index())
                                && member.can_attack(
                                    if mobile {
                                        nav.edge(origin, p, dir)
                                    } else {
                                        crate::movement::navigation::attack_edge(
                                            self.state.rules(),
                                            self.state,
                                            player,
                                            u.owner,
                                            from,
                                            p,
                                            dir,
                                        )
                                    },
                                    embarked,
                                    parked,
                                )
                            {
                                hit(p.index());
                            }
                        }
                    } else if embarked && !self.state.rules().unit(u.kind).flags.fights_embarked {
                        return;
                    } else if self.state.rules().unit(u.kind).domain == Domain::Air || range > 2 {
                        // An aircraft can strike directly below its patrol.
                        let skip =
                            usize::from(self.state.rules().unit(u.kind).domain != Domain::Air);
                        for (p, _) in g.in_radius(origin, range).skip(skip) {
                            if player.discovered.contains(p.index()) {
                                hit(p.index());
                            }
                        }
                    } else {
                        crate::visibility::fire_arc(
                            self.state.rules(),
                            self.state,
                            player,
                            origin,
                            range,
                            through,
                            hit,
                        );
                    }
                };
                if mode == AttackMode::Melee
                    || !can_move
                    || !crate::movement::orders::crowded_for(
                        crate::World::from_parts(self.state, self.runtime),
                        u,
                        self.actor,
                    )
                {
                    scatter(u.plot, u.embarked, false, u.movement);
                }
                if mobile {
                    for a in &self.scratch.paths.results {
                        if a.can_stop
                            && a.plot != u.plot
                            && let Some(mp) = a.unit_remaining
                            && !mp.is_zero()
                        {
                            scatter(a.plot, a.embarked, a.land_remaining.is_none(), mp);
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
                let Some((_, plot)) =
                    origin_for(self.state.rules(), self.state, city.owner, site, next)
                else {
                    continue;
                };
                if !player.visible.contains(plot.index()) || !relevant(&self.scratch, plot, 2, 0) {
                    continue;
                }
                source += 1;
                crate::visibility::fire_arc(
                    self.state.rules(),
                    self.state,
                    player,
                    plot,
                    2,
                    false,
                    |i| {
                        if self.scratch.attackers[i] != source {
                            self.scratch.attackers[i] = source;
                            self.scratch.danger[i] = self.scratch.danger[i].saturating_add(1);
                        }
                    },
                );
            }
        }
        &self.scratch.danger
    }
}
