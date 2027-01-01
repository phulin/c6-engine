//! Observed XP2 military influence. Unlike attack counts this projects
//! strength over movement stops and range without a line-of-fire test.
use super::*;
use c6_core::EntityId;
use combat::CombatTarget;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Influence {
    Military,
    Capture,
    RangedExposure,
}

// Use wide sums so removing a contribution after saturation is exact.
pub(super) struct ThreatMap {
    actor: PlayerId,
    mode: Influence,
    branch: u64,
    topology: u64,
    entries: Vec<Threat>,
    sum: Vec<u32>,
    marked: c6_core::BitSet,
}
struct Threat {
    unit: Unit,
    tick: u64,
    power: u16,
    range: u32,
    sets_one: bool,
    tiles: Vec<PlotId>,
    guards: Vec<PlotId>,
    footprint: Vec<PlotId>,
}
impl Threat {
    fn remove(&self, sum: &mut [u32]) {
        for p in &self.tiles {
            sum[p.index()] -= u32::from(self.power);
        }
    }
}

impl SpatialQueries<'_> {
    /// One contribution per visible hostile, even for overlapping firing arcs.
    pub fn observed_influence(&mut self) -> Vec<u16> {
        let mut out = Vec::new();
        self.observed_influence_into(&mut out);
        out
    }

    /// Detach the scratch buffer for an observed planning pass. Return
    /// it with into_scratch after the last destination has been selected.
    pub fn take_observed_influence(&mut self) -> Vec<u16> {
        let mut out = std::mem::take(&mut self.scratch.danger);
        self.observed_influence_into(&mut out);
        out
    }

    pub fn observed_influence_into(&mut self, out: &mut Vec<u16>) {
        self.project_influence(out, Influence::Military);
    }

    #[cfg(test)]
    /// A civilian risks capture on tiles a hostile unit can enter.
    /// A ranged attack from a different tile cannot capture a settler.
    pub(crate) fn capture_risk(&mut self) -> Vec<u16> {
        let mut out = Vec::new();
        self.project_influence(&mut out, Influence::Capture);
        out
    }

    // Both 0x100a (Standard 44, 142440) and 0x9009 (Standard 43,
    // 124589) add ranged exposure to the activation's capture map.
    pub(crate) fn civilian_danger(&mut self) -> CivilianDanger {
        let mut levels = Vec::new();
        let mut guarded = self.project_influence(&mut levels, Influence::Capture);
        guarded.extend(self.project_influence(&mut levels, Influence::RangedExposure));
        CivilianDanger { levels, guarded }
    }

    fn project_influence(&mut self, out: &mut Vec<u16>, mode: Influence) -> Vec<PlotId> {
        let mut guarded = Vec::new();

        let capture = mode == Influence::Capture;
        let exposure = mode == Influence::RangedExposure;
        self.indexed_reach = false;
        let (r, s, actor) = (self.state.rules(), self.state, self.actor);
        let g = s.board().geometry();
        if !exposure {
            out.clear();
            out.resize(g.plot_count(), 0);
        }
        let Some(player) = s.players().get(actor) else {
            return guarded;
        };
        let derived = s.derived();
        let maps = &mut self.scratch.influence;
        let mut map = maps
            .iter()
            .position(|m| m.actor == actor && m.mode == mode)
            .map(|i| maps.swap_remove(i))
            .filter(|m| m.branch == derived.branch() && m.topology == derived.map.topology())
            .unwrap_or_else(|| ThreatMap {
                actor,
                mode,
                branch: derived.branch(),
                topology: derived.map.topology(),
                marked: c6_core::BitSet::new(g.plot_count()),
                entries: Vec::new(),
                sum: vec![0; g.plot_count()],
            });
        let mut old = std::mem::take(&mut map.entries);
        for (unit, plot) in crate::visibility::observed_units(s, player) {
            let d = r.unit(unit.kind);
            if !s.is_at_war(actor, unit.owner) || !d.is_combat() || d.flags.theological_attack {
                continue;
            }
            // Standard 45, 100261 and 103916. The same 16 HP warrior
            // threatens capture only before starting a retreat. At
            // 126293 a moving 31 HP horseman still threatens both
            // adjacent exits. A quarter of maximum HP is an inferred
            // cutoff. Explorers retain their threat even at 13 HP
            // (Standard 46, 102046).
            if capture
                && !d.flags.explorer
                && unit.hp < Unit::MAX_HP / 4
                && matches!(
                    unit.orders,
                    crate::state::UnitOrders {
                        operation: Some(crate::state::Operation::Active(
                            crate::state::UnitOperation::MoveTo {
                                mode,
                                ..
                            }
                        )),
                        ..
                    } if mode!=crate::state::MoveMode::Attack
                )
            {
                continue;
            }
            let power = combat::influence_strength(s, unit).max(0) as u16;
            let reach = combat::Reach::new(s, unit, AttackMode::Ranged);
            // UnitInfluenceJob reads GetRange once at the observed unit.
            // Every projected firing position uses that same disk.
            let range = if mode == Influence::Military {
                reach.at(s, unit, plot, None)
            } else {
                reach.maximum()
            };
            if exposure && range == 0 {
                continue;
            }
            let mut u = *unit;
            u.plot = plot;
            u.has_moved = false;
            // UnitInfluenceJob resets the formation with its actual MaxMoves.
            // A commander can be outside the observing player's sight.
            let allowance_view = if capture {
                NavView::Observed(actor)
            } else {
                NavView::Observed(unit.owner)
            };
            u.movement = super::super::allowance_in(s, unit, u.plot, u.embarked, allowance_view);
            // Standard 45, 285351. A barbarian horseman with a newly
            // captured builder is limited by its captive even before
            // Enter Formation (286978).
            if capture
                && u.escort.is_none()
                && let Some(pair) = s
                    .barbarian_captures()
                    .iter()
                    .find(|pair| pair.captor == u.id)
                && let Some(captive) = s.units().get(pair.civilian)
                && captive.plot == plot
                && crate::visibility::sees_unit(s, player, captive)
            {
                u.movement = u.movement.min(super::super::allowance_in(
                    s,
                    captive,
                    plot,
                    captive.embarked,
                    NavView::Observed(actor),
                ));
            }
            u.movement_start = u.movement;
            // Standard 43, 117172. The horse archer projects through a
            // marsh held by the opposing scout and through a rainforest
            // held by an allied scout. Neither is a legal firing stop.
            // Standard 46, 197438. The scout threatens a third flat step
            // even with the first two steps in enemy zones of control.
            let scout = capture && range == 0 && d.flags.explorer && u.escort.is_none();
            let target = if scout {
                Target::ScoutCaptureReach
            } else if capture {
                Target::Reach(1)
            } else {
                // UnitInfluenceJob uses the same PlotsOnly flood for civilian
                // routes. A visible defender can be an endpoint, never a parent.
                Target::MilitaryInfluence { ranged: range > 0 }
            };
            if let Some(i) = old.iter().position(|e| e.unit.id == u.id) {
                let e = old.swap_remove(i);
                if e.unit == u
                    && e.range == range
                    && (e.sets_one || e.power == power)
                    && derived.diplomacy <= e.tick
                    && derived.player_tick[u.owner.index()] <= e.tick
                    && derived.player_tick[actor.index()] <= e.tick
                    && e.footprint
                        .iter()
                        .all(|p| derived.tile_tick[p.index()] <= e.tick)
                {
                    map.entries.push(e);
                    continue;
                }
                e.remove(&mut map.sum);
            }
            let view = target.view_for(&u, actor);
            // BreadthFirstPathValid prices the root too. An unfinished
            // hostile Encampment consumes even the reset movement budget
            // (Windows 54, 699928). PlotsOnly needs moves left for range.
            let site = derived.map.site(plot);
            let stopped = !capture
                && d.domain != Domain::Air
                && site.fortified
                && site.owner.is_some_and(|owner| s.is_at_war(u.owner, owner));
            let mobile =
                !stopped && d.domain != Domain::Air && self.threat_origins(&u, true, target);
            let sets_one = exposure || capture && range > 0;
            // Firing disks overlap heavily. Collect their union once per
            // unit, retaining the distinct coastal raid contribution below.
            let marked = &mut map.marked;
            marked.clear();
            let mut tiles = Vec::new();
            let mut movable_land = Vec::new();
            let mut raid_targets = Vec::new();
            let mut guarded = Vec::new();
            let mut ranged_guards = Vec::new();
            // Ranged units can take a settler by entering its tile. For
            // melee units include attacks on occupied tiles below as well.
            if capture && range > 0 {
                tiles.push(plot);
                if mobile {
                    for a in &self.scratch.paths.results {
                        if a.can_stop {
                            tiles.push(a.plot);
                        }
                    }
                }
            } else {
                let raid =
                    crate::modifiers::has_ability(s, unit, c6_rules::RuleFlag::ConductCoastalRaid);

                let mut add = |p: PlotId| {
                    if !marked.insert(p.index()) {
                        return;
                    }
                    if exposure {
                        // A shot at a friendly city or intact Encampment hits
                        // its defenses, leaving a civilian inside sheltered
                        // (Standard 46, 268344).
                        if s.board().owner(p) == Some(actor)
                            && combat::district_target(s, unit.owner, p).is_some()
                        {
                            return;
                        }
                        if s.units_at(p).any(|id| {
                            s.units().get(id).is_some_and(|unit| {
                                unit.owner == actor && r.unit(unit.kind).is_combat()
                            })
                        }) {
                            ranged_guards.push(p);
                        } else {
                            tiles.push(p);
                        }
                        return;
                    }
                    tiles.push(p);
                };
                let melee = if capture && range == 0 && mobile {
                    super::super::profile::Melee::in_view(s, &u, view)
                } else {
                    None
                };
                // Evaluate the guard at the time danger is assessed. A healthy
                // warrior protects the builder's destination (Standard 45, 93369),
                // but a warrior with 3 HP cannot hold it (Standard 42, 81086).
                let mut exposed = |p, affordable: bool| {
                    let mut occupied = false;
                    for defender in s.units_at(p).filter_map(|id| s.units().get(id)) {
                        if defender.owner != actor {
                            // Standard 46, 193554. A scout can attack the
                            // city-state warrior. Its tile is unsafe for a
                            // builder even though the scout cannot enter it.
                            occupied |= s.is_at_war(u.owner, defender.owner)
                                && r.unit(defender.kind).on_primary_layer()
                                && r.unit(defender.kind).is_combat()
                                && crate::visibility::sees_unit(s, player, defender);
                            continue;
                        }
                        let def = r.unit(defender.kind);
                        // A passing trader is on another layer. It cannot
                        // turn an unaffordable hill into a melee target.
                        occupied |= def.on_primary_layer();
                        if def.domain != Domain::Air && def.is_combat() && def.on_primary_layer() {
                            let plan = combat::AttackPlan {
                                attacker: u.id,
                                target: CombatTarget::Unit(defender.id),
                                mode: AttackMode::Melee,
                                target_plot: p,
                                priority: false,
                                defense: Default::default(),
                            };
                            if combat::forecast_counter(s, plan, actor).defender_damage
                                < i32::from(defender.hp)
                            {
                                if affordable
                                    && !s.city_at_plot(p).is_some_and(|(_, c)| c.owner == actor)
                                    && !guarded.contains(&p)
                                {
                                    guarded.push(p);
                                }
                                return false;
                            }
                        }
                    }
                    occupied
                };
                let mut project = |from, embarked, parked, locked: bool, budget: Option<_>| {
                    let range = if exposure {
                        reach.at(s, &u, from, Some(actor))
                    } else {
                        range
                    };
                    if raid && mode == Influence::Military && !s.board().terrain(from).is_water() {
                        movable_land.push(from);
                    }
                    for (p, _) in g.in_radius(from, range) {
                        add(p)
                    }
                    if capture && budget.is_some_and(MovementPoints::is_zero) {
                        return;
                    }
                    if let Some(m) = &melee {
                        let nav = self
                            .scratch
                            .nav
                            .view(s, u.owner, view)
                            .expect("observing player");
                        for (dir, p) in g.neighbors_raw(from).into_iter().enumerate() {
                            if p.is_none() || !player.discovered.contains(p.index()) {
                                continue;
                            }
                            let edge = nav.edge(from, p, dir);
                            // A control zone ends the path, but a melee unit with
                            // personal MP can still attack from there. Price the
                            // last edge for an empty destination where a civilian
                            // might move (Standard 42, 139770 and 20834).
                            if !m.can_attack(edge, embarked, parked) {
                                continue;
                            }
                            // Standard 44, 253163. The scout can attack both
                            // defenders, but cannot pay the last edge onto
                            // the chariot’s rainforest hill. Price that edge
                            // without the guard when testing civilian transit.
                            if !exposed(
                                p,
                                budget.is_none_or(|mp| {
                                    let mut open = edge;
                                    open.occupants = Default::default();
                                    m.can_enter_with(open, embarked, mp)
                                }),
                            )
                            // Only a lone unit can spend personal moves
                            // after its formation balance reaches zero.
                            && !(locked
                                && u.escort.is_none()
                                && budget.is_some_and(|mp| m.can_enter_with(edge, embarked, mp)))
                            {
                                continue;
                            }
                            add(p)
                        }
                    }
                    if raid {
                        for p in g.neighbors_raw(from) {
                            if p.is_some()
                                && if mode == Influence::Military {
                                    !s.board().terrain(p).is_water()
                                } else {
                                    player.discovered.contains(p.index())
                                        && !player.remembered[p.index()].terrain.is_water()
                                }
                            {
                                if mode == Influence::Military {
                                    raid_targets.push(p);
                                }
                                add(p)
                            }
                        }
                    }
                };
                if !stopped || range == 0 {
                    project(plot, u.embarked, false, false, None);
                }
                if mobile {
                    for a in &self.scratch.paths.results {
                        // PlotsOnly checks placement after search, including
                        // first steps into unexplored water (56, 1296596).
                        if a.can_stop
                            && let Some(mp) = a.unit_remaining
                        {
                            project(
                                a.plot,
                                a.embarked,
                                a.land_remaining.is_none(),
                                a.remaining.is_zero(),
                                Some(mp),
                            )
                        }
                    }
                }
            }
            // A defender outside the scout's sight may also have appeared
            // as an empty movement stop. Keep its projected transit risk
            // without double-counting it as a capturable destination.
            if !guarded.is_empty() {
                tiles.retain(|p| !guarded.contains(p));
            }
            if capture && range > 0 {
                tiles.retain(|p| marked.insert(p.index()));
            }
            movable_land.sort_unstable();
            movable_land.dedup();
            // Movable tiles are excluded from the ranged set. Only the
            // separate coastal raid ring may contribute a second hit.
            tiles.extend(
                movable_land
                    .into_iter()
                    .filter(|p| raid_targets.contains(p)),
            );
            let power = if sets_one { 1 } else { power };
            for p in &tiles {
                map.sum[p.index()] += u32::from(power);
            }
            guarded.extend(ranged_guards);
            // Include blocked approaches and the neighbouring controllers.
            // Expand each distinct source once, even when it is both a
            // legal stop and a projected target.
            marked.clear();
            let mut footprint = Vec::new();
            let stops = if mobile {
                self.scratch.paths.results.as_slice()
            } else {
                &[]
            };
            for p in std::iter::once(plot)
                .chain(tiles.iter().copied())
                .chain(guarded.iter().copied())
                .chain(stops.iter().map(|a| a.plot))
            {
                if marked.insert(p.index()) {
                    footprint.push(p);
                }
            }
            for i in 0..footprint.len() {
                for n in g.neighbors_raw(footprint[i]) {
                    if n.is_some() && marked.insert(n.index()) {
                        footprint.push(n);
                    }
                }
            }
            map.entries.push(Threat {
                unit: u,
                tick: derived.tick,
                range,
                power,
                sets_one,
                tiles,
                guards: guarded,
                footprint,
            });
        }
        for e in old {
            e.remove(&mut map.sum);
        }
        // A ranged capture sets risk to one even after a melee contribution.
        // Preserve that ordering and the overlay on the capture map.
        if capture && map.entries.iter().any(|e| e.sets_one) {
            for e in &map.entries {
                for p in &e.tiles {
                    let v = &mut out[p.index()];
                    *v = if e.sets_one {
                        1
                    } else {
                        v.saturating_add(e.power)
                    };
                }
            }
        } else {
            for (value, &sum) in out.iter_mut().zip(&map.sum) {
                if !exposure {
                    *value = sum.min(u16::MAX.into()) as u16;
                } else if sum > 0 {
                    *value = 1;
                }
            }
        }
        for e in &map.entries {
            for &p in &e.guards {
                if !guarded.contains(&p) {
                    guarded.push(p);
                }
            }
        }
        self.scratch.influence.push(map);
        if capture {
            // A melee attack on a city targets its defenses. A civilian
            // inside cannot be captured by entering the tile as on open
            // ground (Standard seed 43, action 42961).
            for &id in &player.cities {
                if let Some(city) = s.cities().get(id) {
                    out[city.plot.index()] = 0;
                }
            }
        } else {
            self.site_influence(out, exposure);
        }
        guarded
    }
    fn site_influence(&self, out: &mut [u16], exposure: bool) {
        let (r, s, actor) = (self.state.rules(), self.state, self.actor);
        let g = s.board().geometry();
        let player = s.players().get(actor).unwrap();
        // Apply friendly cover after all opponents. Friendly batteries
        // can attenuate positive influence to one, never to zero.
        for friendly in [false, true] {
            // Standard 43, 207707. The settler avoids the wooded hill
            // beside a visible hostile city even without walls. Friendly
            // cover and feature danger only adjust military influence.
            if friendly && exposure {
                return;
            }
            for (id, city) in s.cities().iter() {
                if if friendly {
                    city.owner != actor
                } else {
                    !s.is_at_war(actor, city.owner)
                } {
                    continue;
                }
                // XP2 creates a non-defensive district when a wonder
                // starts. Standard 45, 290524 avoids the ring around
                // the unfinished Oracle just like an ordinary district.
                if !friendly {
                    for &(_, plot) in &city.wonder_districts {
                        if player.visible.contains(plot.index()) {
                            for (p, _) in g.in_radius(plot, 1).skip(1) {
                                out[p.index()] = out[p.index()].saturating_add(1);
                            }
                        }
                    }
                }
                // The center already belongs to the district list. Count
                // every visible district once, even with no shot remaining.
                for &did in &city.districts {
                    let Some(d) = s.districts().get(did) else {
                        continue;
                    };
                    let plot = d.plot;
                    if !friendly && !player.visible.contains(plot.index()) {
                        continue;
                    }
                    let target = if plot == city.plot {
                        Some(CombatTarget::City(id))
                    } else if d.max_hp > 0 && r.district(d.kind).defensible {
                        Some(CombatTarget::District(did))
                    } else {
                        None
                    };
                    if let Some(t) = target {
                        let value = combat::site_strength(s, t).max(0) as u16;
                        let here = &mut out[plot.index()];
                        if friendly && value > 0 {
                            *here = 0
                        } else if !friendly {
                            *here = here.saturating_add(value)
                        }
                    }
                    // CanAttack uses live walls. The command checks
                    // completion, pillage and remaining shots separately.
                    let shooting = target.is_some()
                        && if plot == city.plot {
                            city.outer_hp > 0
                        } else {
                            combat::district_outer_hp(d, city.outer_max_hp) > 0
                        };
                    let strength = if shooting {
                        combat::city_strike_strength(s, id).max(0) as u16
                    } else {
                        0
                    };
                    let (radius, power) = if strength > 0 {
                        (2, strength)
                    } else if friendly {
                        continue;
                    } else {
                        (1, 1)
                    };
                    for (p, _) in g.in_radius(plot, radius).skip(1) {
                        let value = &mut out[p.index()];
                        if !friendly {
                            *value = value.saturating_add(power)
                        } else if *value > 0 {
                            *value = value.saturating_sub(power).max(1)
                        }
                    }
                }
            }
        }
        // XP2 military influence reads live feature hazards even in fog,
        // after friendly reductions. Exposure returns before this pass.
        for (i, value) in out.iter_mut().enumerate() {
            let plot = PlotId::from_index(i);
            *value = value.saturating_add(u16::from(
                s.board().feature_danger(plot, s.board().feature(plot)),
            ));
        }
    }
}
