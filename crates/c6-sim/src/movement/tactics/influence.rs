//! Observed XP2 military influence. Unlike attack counts this projects
//! strength over movement stops and range without a line-of-fire test.
use super::*;
use c6_core::EntityId;
use combat::CombatTarget;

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
        self.project_influence(out, false);
    }

    /// A civilian risks capture on tiles a hostile unit can enter.
    /// A ranged attack from a different tile cannot capture a settler.
    pub(crate) fn capture_risk(&mut self) -> Vec<u16> {
        let mut out = Vec::new();
        self.project_influence(&mut out, true);
        out
    }

    // 0x100a also avoids undefended ground within a ranged unit's
    // current reach, even across rough terrain (Standard 44, 142440).
    pub(super) fn add_ranged_exposure(&self, out: &mut [u16]) {
        let (r, s, rt, actor) = (self.rules, self.state, self.runtime, self.actor);
        let Some(player) = s.players().get(actor) else {
            return;
        };
        for (u, plot) in crate::visibility::observed_units(r, s, rt, player) {
            if !s.is_at_war(actor, u.owner) || !r.unit(u.kind).is_combat() {
                continue;
            }
            let range =
                combat::Reach::new(r, s, u, AttackMode::Ranged).at(r, s, rt, u, plot, Some(actor));
            if range == 0 {
                continue;
            }
            for (p, _) in s.board().geometry().in_radius(plot, range) {
                if s.city_at_plot(p).is_some_and(|(_, c)| c.owner == actor)
                    || rt.units_at(p).any(|id| {
                        s.units().get(id).is_some_and(|unit| {
                            unit.owner == actor && r.unit(unit.kind).is_combat()
                        })
                    })
                {
                    continue;
                }
                out[p.index()] = 1;
            }
        }
    }

    fn project_influence(&mut self, out: &mut Vec<u16>, capture: bool) {
        self.indexed_reach = false;
        let (r, s, rt, actor) = (self.rules, self.state, self.runtime, self.actor);
        let g = s.board().geometry();
        out.clear();
        out.resize(g.plot_count(), 0);
        let Some(player) = s.players().get(actor) else {
            return;
        };
        self.scratch.attackers.clear();
        self.scratch.attackers.resize(g.plot_count(), 0);
        for (unit, plot) in crate::visibility::observed_units(r, s, rt, player) {
            let d = r.unit(unit.kind);
            if !s.is_at_war(actor, unit.owner) || !d.is_combat() || d.flags.theological_attack {
                continue;
            }
            // Standard 45, 100261 and 103916. The same wounded warrior
            // threatens capture before starting a retreat. Approximate
            // withdrawal with the assault team's 66% damage threshold
            // and an active non-attack move. Explorers are outside
            // that tactical team. A scout at 13 HP following a move
            // order still threatens a builder (Standard 46, 102046).
            if capture
                && !d.flags.explorer
                && (Unit::MAX_HP - unit.hp) * 100 >= Unit::MAX_HP * 66
                && matches!(
                    unit.standing_order,
                    c6_state::StandingOrder::MoveTo {
                        allow_attack: false,
                        ..
                    }
                )
            {
                continue;
            }
            let power = combat::influence_strength(r, s, unit).max(0) as u16;
            let reach = combat::Reach::new(r, s, unit, AttackMode::Ranged);
            let range = reach.maximum();
            let mut u = *unit;
            u.plot = plot;
            u.has_moved = false;
            u.movement = super::super::allowance_in(
                r,
                s,
                unit,
                u.plot,
                u.embarked,
                NavView::Observed(actor),
            );
            u.movement_start = u.movement;
            let mobile = d.domain != Domain::Air && self.threat_origins(&u, true, capture);
            // Ranged units can take a settler by entering its tile. For
            // melee units include attacks on occupied tiles below as well.
            if capture && range > 0 {
                out[plot.index()] = 1;
                if mobile {
                    for a in &self.scratch.paths.results {
                        if a.can_stop {
                            out[a.plot.index()] = 1;
                        }
                    }
                }
                continue;
            }
            let raid =
                crate::modifiers::has_ability(r, s, unit, c6_rules::RuleFlag::ConductCoastalRaid);
            let markers = &mut self.scratch.attackers;
            let mut add = |p: PlotId| {
                let i = p.index();
                let key = u.id.index() as u32 + 1;
                if markers[i] != key {
                    markers[i] = key;
                    out[i] = out[i].saturating_add(power);
                }
            };
            let melee = if range == 0 && mobile {
                super::super::profile::Melee::in_view(r, s, &u, NavView::Observed(actor))
            } else {
                None
            };
            // Evaluate the guard at the time danger is assessed. A healthy
            // warrior protects the builder's destination (Standard 45, 93369),
            // but a warrior with 3 HP cannot hold it (Standard 42, 81086).
            let exposed = |p| {
                let mut occupied = false;
                for defender in rt.units_at(p).filter_map(|id| s.units().get(id)) {
                    if defender.owner != actor {
                        continue;
                    }
                    occupied = true;
                    let def = r.unit(defender.kind);
                    if def.domain != Domain::Air && def.is_combat() && def.on_primary_layer() {
                        let plan = combat::AttackPlan {
                            attacker: u.id,
                            target: CombatTarget::Unit(defender.id),
                            mode: AttackMode::Melee,
                            target_plot: p,
                            priority: false,
                            defense: Default::default(),
                        };
                        if combat::forecast_counter(r, s, rt, plan, actor).defender_damage
                            < i32::from(defender.hp)
                        {
                            return false;
                        }
                    }
                }
                occupied
            };
            let mut project = |from, embarked, can_attack: bool, parked, locked: Option<_>| {
                let range = reach.at(r, s, rt, &u, from, Some(actor));
                for (p, _) in g.in_radius(from, range) {
                    add(p)
                }
                if !can_attack {
                    return;
                }
                if let Some(m) = &melee {
                    let nav = &self.scratch.nav;
                    for (dir, p) in g.neighbors_raw(from).into_iter().enumerate() {
                        if p.is_none() || !player.discovered.contains(p.index()) {
                            continue;
                        }
                        let edge = nav.edge(from, p, dir);
                        // A control zone ends the path, but a melee unit with
                        // personal MP can still attack from there. Price the
                        // last edge for an empty destination where a civilian
                        // might move (Standard 42, 139770 and 20834).
                        if capture
                            && !exposed(p)
                            && !locked.is_some_and(|mp| m.can_enter_with(edge, embarked, mp))
                        {
                            continue;
                        }
                        if m.can_attack(edge, embarked, parked) {
                            add(p)
                        }
                    }
                }
                if raid {
                    for p in g.neighbors_raw(from) {
                        if p.is_some()
                            && player.discovered.contains(p.index())
                            && !player.remembered[p.index()].terrain.is_water()
                        {
                            add(p)
                        }
                    }
                }
            };
            project(plot, u.embarked, true, false, None);
            if mobile {
                for a in &self.scratch.paths.results {
                    if a.can_stop
                        && let Some(mp) = a.unit_remaining
                        && (range == 0 || !mp.is_zero())
                    {
                        project(
                            a.plot,
                            a.embarked,
                            !mp.is_zero(),
                            a.land_remaining.is_none(),
                            a.remaining.is_zero().then_some(mp),
                        )
                    }
                }
            }
        }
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
            self.site_influence(out);
        }
    }
    fn site_influence(&self, out: &mut [u16]) {
        let (r, s, rt, actor) = (self.rules, self.state, self.runtime, self.actor);
        let g = s.board().geometry();
        let player = s.players().get(actor).unwrap();
        // Apply friendly cover after all opponents. Friendly batteries
        // can attenuate positive influence to one, never to zero.
        for friendly in [false, true] {
            for (id, city) in s.cities().iter() {
                if if friendly {
                    city.owner != actor
                } else {
                    !s.is_at_war(actor, city.owner)
                } {
                    continue;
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
                        let value = combat::site_strength(r, s, rt, t).max(0) as u16;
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
                    if friendly && !shooting {
                        continue;
                    }
                    let (radius, power) = if shooting {
                        (2, combat::city_strike_strength(r, s, id).max(0) as u16)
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
        // Feature danger is added after all city reductions. Only the
        // discovered map contributes, including the last seen feature in fog.
        for i in player.discovered.iter_ones() {
            let plot = PlotId::from_index(i);
            let feature = if player.visible.contains(i) {
                s.board().feature(plot)
            } else {
                player.remembered[i].feature
            };
            out[i] = out[i].saturating_add(u16::from(s.board().feature_danger(plot, feature)));
        }
    }
}
