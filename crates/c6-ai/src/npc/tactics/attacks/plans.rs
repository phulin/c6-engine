//! Planning::Manager initializes one planner per unit at activation.
//! A declaration of war reruns only those planners. No routes, assignments
//! or occupants belong here. Those are chosen when a controller acts.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct Plans {
    sources: Vec<Source>,
    // FindUnitsInStrikingDistance and FindNearbyTarget iterate the player's
    // target list. Roads can extend reach beyond SetupTargets' combat radius.
    targets: Vec<Observed>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Observed {
    id: UnitId,
    owner: PlayerId,
    plot: PlotId,
    priority: Option<Priority>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    id: UnitId,
    kind: c6_core::UnitKind,
    stops: Vec<Stop>,
    // Freeze naval bids with the activation planner. An earlier movement
    // can reveal more coast before this ship acts, including across a save.
    patrol: Option<Vec<PlotId>>,
    occupations: Vec<Entry>,
    rampage: Vec<rampage::Target>,
    // Initialize resets this bit. Reinitialize on war reruns simulations
    // without clearing a previously observed strict overkill.
    potential_kill: bool,
    attacks: Vec<Prediction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Prediction {
    pub target: CombatTarget,
    pub target_plot: PlotId,
    pub mode: AttackMode,
    pub origin: PlotId,
    pub turn: u32,
    pub damage: i32,
    pub kills: bool,
    pub tracked_hp: Option<i16>,
    pub self_damage: i32,
    pub reply: i32,
    pub reply_cost: i32,
    pub priority: Option<Priority>,
}

impl Prediction {
    pub(super) fn simulate(
        v: &PlayerView<'_>,
        u: &Unit,
        a: AttackOption,
        origin: PlotId,
        turn: u32,
        priority: Option<Priority>,
    ) -> Option<Self> {
        let counter = match a.target {
            CombatTarget::Unit(id)
                if priority != Some(Priority::High) || camps::designated(v, u) =>
            {
                Some(v.forecast_return_at(u.id, id, origin)?)
            }
            CombatTarget::Unit(_) => None,
            _ => v.projected_site_return_at(u.id, a.target_plot, origin),
        };
        Some(Self {
            target: a.target,
            target_plot: a.target_plot,
            mode: a.mode,
            origin,
            turn,
            damage: a.forecast.defender_damage.max(a.forecast.wall_damage),
            tracked_hp: None,
            kills: a.forecast.defender_damage >= i32::from(a.target_hp),
            self_damage: a.forecast.attacker_damage,
            reply: counter.map_or(0, |c| c.defender_damage),
            reply_cost: counter.map_or(0, |c| c.attacker_damage),
            priority,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Stop {
    pub plot: PlotId,
    pub turn: u32,
    pub remaining: c6_core::MovementPoints,
    pub embarked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub target: UnitId,
    pub origin: PlotId,
    pub turn: u32,
    pub damage: i32,
}

impl Plans {
    pub(super) fn attacks(&self, id: UnitId) -> &[Prediction] {
        self.sources
            .iter()
            .find(|s| s.id == id)
            .map_or(&[], |s| s.attacks.as_slice())
    }

    pub(super) fn tracked(&self, unit: UnitId, target: CombatTarget, plot: PlotId) -> bool {
        self.attacks(unit)
            .iter()
            .any(|a| a.tracked_hp.is_some() && a.target == target && a.target_plot == plot)
    }

    fn source(&self, id: UnitId) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }

    pub(in crate::npc::tactics) fn retain_sources(&mut self, v: &PlayerView<'_>) {
        self.sources
            .retain(|s| v.own_unit(s.id).is_some_and(|u| u.kind == s.kind));
    }

    pub(in crate::npc::tactics) fn has_kill(&self, id: UnitId) -> bool {
        self.source(id).is_some_and(|s| s.potential_kill)
    }
    pub(in crate::npc::tactics) fn patrol(&self, id: UnitId) -> Option<&[PlotId]> {
        self.source(id)?.patrol.as_deref()
    }
    pub(in crate::npc::tactics) fn stops(&self, id: UnitId) -> &[Stop] {
        self.source(id).map_or(&[], |s| &s.stops)
    }
    pub(in crate::npc::tactics) fn rampage(&self, id: UnitId) -> &[rampage::Target] {
        self.source(id).map_or(&[], |s| &s.rampage)
    }
    pub(super) fn entries(&self, id: UnitId) -> &[Entry] {
        self.source(id).map_or(&[], |s| &s.occupations)
    }
    fn observed(&self, e: &c6_view::VisibleUnit) -> Option<&Observed> {
        self.targets
            .iter()
            .find(|t| t.id == e.id && t.owner == e.owner && t.plot == e.plot)
    }
    pub(in crate::npc::tactics) fn targeted(&self, id: UnitId, e: &c6_view::VisibleUnit) -> bool {
        self.source(id).is_some() && self.observed(e).is_some()
    }
    pub(super) fn tier(&self, e: &c6_view::VisibleUnit) -> Option<Priority> {
        self.observed(e)?.priority
    }
    pub(in crate::npc::tactics) fn low_priority(&self, e: &c6_view::VisibleUnit) -> bool {
        self.tier(e) == Some(Priority::Low)
    }
    pub(in crate::npc::tactics) fn reaches(&self, id: UnitId, p: PlotId, turns: u32) -> bool {
        self.stops(id).iter().any(|a| a.plot == p && a.turn < turns)
    }
    // CanReach tests formation occupancy at recruitment, only for a ring.
    pub(super) fn recruits(&self, v: &PlayerView<'_>, u: &Unit, e: &c6_view::VisibleUnit) -> bool {
        if !self.targeted(u.id, e) {
            return false;
        }
        let range = occupation::weapon_range(v, u);
        self.ring(v, u, e.plot, range, v.rules().unit(u.kind).ranged != 0, 2)
            .is_some()
    }
    pub(in crate::npc::tactics) fn ring(
        &self,
        v: &PlayerView<'_>,
        u: &Unit,
        target: PlotId,
        range: u32,
        needs_moves: bool,
        turns: u32,
    ) -> Option<PlotId> {
        let d = v.rules().unit(u.kind);
        self.stops(u.id)
            .iter()
            .find(|a| {
                a.turn < turns
                    && (!needs_moves || !a.remaining.is_zero())
                    && v.distance(a.plot, target) == range
                    && (range == 0
                        || a.plot == u.plot
                        || !v.owned_units().any(|(_, other)| {
                            other.plot == a.plot
                                && v.rules().unit(other.kind).formation == d.formation
                        }))
            })
            .map(|a| a.plot)
    }

    pub(in crate::npc::tactics) fn prepare(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
        opening: bool,
        sites: &[PlotId],
    ) {
        if opening {
            targets
                .stops
                .retain(|id, (key, _)| key.owner() != v.actor() || v.own_unit(*id).is_some());
            self.sources = v
                .owned_units()
                .filter(|(_, u)| {
                    let d = v.rules().unit(u.kind);
                    // Safety and first-turn settlement use the same planner
                    // as combat. A later recruit has no activation reach.
                    d.domain != Domain::Air
                })
                .map(|(id, u)| Source {
                    id,
                    kind: u.kind,
                    stops: Vec::new(),
                    patrol: None,
                    occupations: Vec::new(),
                    rampage: Vec::new(),
                    potential_kill: false,
                    attacks: Vec::new(),
                })
                .collect();
        }
        self.targets.clear();
        for e in &targets.enemies {
            let d = v.rules().unit(e.kind);
            let tier = if d.on_primary_layer() {
                if d.is_combat() {
                    if v.visible_field_target(e.plot) != Some(CombatTarget::Unit(e.id)) {
                        continue;
                    }
                } else if !targets.single_primary_target(v, e) {
                    continue;
                }
                v.visible_threat(e.id).map(|t| priority(v, targets, t))
            } else if v
                .visible_occupation_target(e.id)
                .is_some_and(|act| occupation::exposed(v, targets, e.plot, act))
            {
                None
            } else {
                continue;
            };
            self.targets.push(Observed {
                id: e.id,
                owner: e.owner,
                plot: e.plot,
                priority: tier,
            });
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
        for source in &mut self.sources {
            source.attacks.clear();
            source.occupations.clear();
            source.stops.clear();
            source.patrol = q.naval_camp_patrol(source.id);
            source.rampage.clear();
            let Some(u) = v.own_unit(source.id) else {
                continue;
            };
            let def = v.rules().unit(u.kind);
            if let Some((_, stops)) = targets
                .stops
                .get(&u.id)
                .filter(|(key, _)| q.reach_current(key))
            {
                source.stops.clone_from(stops);
            } else {
                source
                    .stops
                    .extend(q.planning_reach(u.id).iter().map(|a| Stop {
                        plot: a.plot,
                        turn: a.turn,
                        remaining: a.remaining,
                        embarked: a.embarked,
                    }));
                if let Some(key) = q.reach_revision(u.id) {
                    targets.stops.insert(u.id, (key, source.stops.clone()));
                } else {
                    targets.stops.remove(&u.id);
                }
            }
            if !def.is_combat() {
                continue;
            }
            let range = occupation::weapon_range(v, u);
            let radius = 2 * (v.movement_allowance(u.id).unwrap().q8() / 256) + range;
            for e in &targets.enemies {
                let d = v.rules().unit(e.kind);
                if v.distance(u.plot, e.plot) > radius {
                    continue;
                }
                let Some(target) = self.targets.iter().find(|t| t.id == e.id) else {
                    continue;
                };
                if !d.on_primary_layer() {
                    source.entry(v, &mut q, u, e, i32::from(e.hp) * 3 / 2);
                } else if !d.is_combat() {
                    if support::is_support(v, e.kind) {
                        source.entry(v, &mut q, u, e, i32::from(e.hp));
                    }
                    for p in q.candidate_positions(u.id, AttackMode::Melee, e.plot, true) {
                        let damage = if support::is_support(v, e.kind) {
                            i32::from(e.hp)
                        } else {
                            150
                        };
                        source.potential_kill |= damage > i32::from(e.hp);
                        source.attacks.push(Prediction {
                            target: CombatTarget::Unit(e.id),
                            target_plot: e.plot,
                            mode: AttackMode::Melee,
                            origin: p.plot,
                            turn: p.turn,
                            damage,
                            tracked_hp: None,
                            kills: true,
                            self_damage: 0,
                            reply: 0,
                            reply_cost: 0,
                            priority: Some(Priority::Capture),
                        });
                    }
                } else if let Some(tier) = target.priority {
                    source.project(v, &mut q, u, e.plot, Some(tier));
                }
            }
            for &plot in sites {
                if v.distance(u.plot, plot) <= radius {
                    source.project(v, &mut q, u, plot, None);
                }
            }
            q.naval_contacts(u.id, |c| {
                let damage = c.strike.defender_damage;
                let target = CombatTarget::Unit(c.unit);
                if source
                    .attacks
                    .iter()
                    .any(|a| a.target == target && a.origin == c.origin)
                {
                    return;
                }
                let high = v.own_camps().any(|camp| {
                    v.distance(camp, c.plot) <= 4
                        || c.range.is_some_and(|r| v.distance(camp, c.plot) <= r + 1)
                });
                source.potential_kill |= damage > i32::from(c.hp);
                source.attacks.push(Prediction {
                    target,
                    target_plot: c.plot,
                    origin: c.origin,
                    mode: AttackMode::Melee,
                    turn: c.turn,
                    damage,
                    kills: damage >= i32::from(c.hp),
                    tracked_hp: Some(c.hp),
                    self_damage: c.strike.attacker_damage,
                    reply: c.reply.defender_damage,
                    reply_cost: c.reply.attacker_damage,
                    priority: Some(if high {
                        Priority::High
                    } else if c.escort {
                        Priority::Medium
                    } else {
                        Priority::Low
                    }),
                });
            });
            if u.tribe.is_some() {
                source.rampage = rampage::collect(v, targets, u, radius, |plot| {
                    source.attacks.iter().any(|a| a.target_plot == plot)
                        || source.occupations.iter().any(|a| {
                            self.targets
                                .iter()
                                .any(|t| t.id == a.target && t.plot == plot)
                        })
                });
            }
        }
        *scratch = q.into_scratch(None);
    }
}
impl Source {
    fn entry(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        u: &Unit,
        e: &c6_view::VisibleUnit,
        damage: i32,
    ) {
        let before = self.occupations.len();
        let def = v.rules().unit(u.kind);
        if def.range > 0 || e.plot == u.plot {
            if let Some(a) = self
                .stops
                .iter()
                .find(|a| a.plot == e.plot && (!a.embarked || def.flags.fights_embarked))
            {
                let delay =
                    a.plot != u.plot && (a.remaining.is_zero() || !v.can_attack_after_moving(u.id));
                self.occupations.push(Entry {
                    target: e.id,
                    origin: a.plot,
                    turn: a.turn + 1 + u32::from(delay),
                    damage,
                });
            }
        } else {
            for p in q.candidate_positions(u.id, AttackMode::Melee, e.plot, true) {
                if !self.occupations[before..]
                    .iter()
                    .any(|x| x.origin == p.plot)
                {
                    self.occupations.push(Entry {
                        target: e.id,
                        origin: p.plot,
                        turn: p.turn,
                        damage,
                    });
                }
            }
        }
        self.potential_kill |= self.occupations.len() > before && damage > i32::from(e.hp);
    }

    fn project(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        u: &Unit,
        plot: PlotId,
        priority: Option<Priority>,
    ) {
        for mode in [AttackMode::Bombard, AttackMode::Ranged, AttackMode::Melee] {
            if !v.rules().unit(u.kind).supports_attack_mode(mode) {
                continue;
            }
            let positions = q.candidate_positions(u.id, mode, plot, false);
            if positions.is_empty() {
                continue;
            }
            let Some(a) = v.projected_attack(u.id, mode, plot) else {
                continue;
            };
            if matches!(a.target, CombatTarget::Unit(_)) != priority.is_some() {
                continue;
            }
            for p in positions {
                if let Some(prediction) = Prediction::simulate(v, u, a, p.plot, p.turn, priority) {
                    self.potential_kill |= prediction.damage > i32::from(a.target_hp);
                    self.attacks.push(prediction);
                }
            }
        }
    }
}
