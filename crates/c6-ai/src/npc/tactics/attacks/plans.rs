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
    ) -> Self {
        let counter = match a.target {
            CombatTarget::Unit(id) => v.forecast_return_at(u.id, id, origin),
            _ => v.projected_site_return_at(u.id, a.target_plot, origin),
        };
        let damage = a.forecast.defender_damage.max(a.forecast.wall_damage);
        Self {
            target: a.target,
            target_plot: a.target_plot,
            mode: a.mode,
            origin,
            turn,
            damage,
            tracked_hp: None,
            kills: damage >= i32::from(a.target_hp),
            self_damage: a.forecast.attacker_damage,
            reply: counter.map_or(0, |c| c.defender_damage),
            reply_cost: counter.map_or(0, |c| c.attacker_damage),
            priority,
        }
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
    pub(in crate::npc::tactics) fn naval_target(
        &self,
        id: UnitId,
        ranged: bool,
    ) -> Option<CombatTarget> {
        self.attacks(id)
            .iter()
            .find(|a| !matches!(a.target, CombatTarget::Unit(_)))
            .map(|a| a.target)
            .or_else(|| {
                ranged
                    .then(|| {
                        self.attacks(id)
                            .iter()
                            .find(|a| {
                                matches!(
                                    a.priority,
                                    Some(Priority::Low | Priority::Medium | Priority::High)
                                )
                            })
                            .map(|a| a.target)
                    })
                    .flatten()
            })
    }

    // OperationAttackTarget retains the first position at the earliest
    // attack turn. A position occupied already requires no movement order.
    pub(in crate::npc::tactics) fn camp_position(&self, u: &Unit, goal: PlotId) -> Option<PlotId> {
        self.attacks(u.id)
            .iter()
            .filter(|a| a.target_plot == goal)
            .min_by_key(|a| a.turn)
            .filter(|a| a.turn != 0 && a.origin != u.plot)
            .map(|a| a.origin)
    }

    pub(super) fn attacks(&self, id: UnitId) -> &[Prediction] {
        self.sources
            .iter()
            .find(|s| s.id == id)
            .map_or(&[], |s| s.attacks.as_slice())
    }

    pub(super) fn has_planner(&self, id: UnitId) -> bool {
        self.source(id).is_some()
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
    pub(super) fn target_index(&self, plot: PlotId) -> usize {
        self.targets
            .iter()
            .position(|t| t.plot == plot)
            .unwrap_or(usize::MAX)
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
        self.stops(u.id)
            .iter()
            .find(|a| {
                a.turn < turns
                    && (!needs_moves || !a.remaining.is_zero())
                    && v.distance(a.plot, target) == range
                    && (range == 0 || a.plot == u.plot || !v.friendly_blocker(u.id, a.plot))
            })
            .map(|a| a.plot)
    }

    pub(in crate::npc::tactics) fn prepare(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        scratch: &mut SpatialScratch,
        opening: bool,
        sites: &[PlotId],
    ) {
        if opening {
            self.sources = v
                .owned_units()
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
                    if v.is_visible(e.plot)
                        && v.visible_field_target(e.plot) != Some(CombatTarget::Unit(e.id))
                    {
                        continue;
                    }
                } else if !targets.single_primary_target(v, e) {
                    continue;
                }
                v.npc_threat(e.id).map(|t| priority(v, t))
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
            if def.domain == Domain::Air {
                continue;
            }
            source
                .stops
                .extend(q.planning_reach(u.id).iter().map(|a| Stop {
                    plot: a.plot,
                    turn: a.turn,
                    remaining: a.remaining,
                    embarked: a.embarked,
                }));
            if !def.is_combat() {
                continue;
            }
            let radius = q.planning_radius(u.id, 2);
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
                    if support::is_support(v, e.kind) && v.is_visible(e.plot) {
                        if def.range > 0 {
                            let mode = if def.bombard > 0 {
                                AttackMode::Bombard
                            } else {
                                AttackMode::Ranged
                            };
                            for p in q.candidate_positions(u.id, mode, e.plot, false) {
                                source.occupations.push(Entry {
                                    target: e.id,
                                    origin: p.plot,
                                    turn: p.turn,
                                    damage: 100,
                                });
                                source.potential_kill |= e.hp < 100;
                            }
                        } else {
                            source.entry(v, &mut q, u, e, 100);
                        }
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
            q.pursuit_attacks(u.id, |c| {
                let damage = c.strike.defender_damage;
                let target = CombatTarget::Unit(c.unit);
                if source
                    .attacks
                    .iter()
                    .any(|a| a.target == target && a.origin == c.origin)
                {
                    return;
                }
                let Some(tier) = self
                    .targets
                    .iter()
                    .find(|e| e.id == c.unit)
                    .and_then(|e| e.priority)
                else {
                    return;
                };
                source.potential_kill |= damage > i32::from(c.hp);
                source.attacks.push(Prediction {
                    target,
                    target_plot: c.plot,
                    origin: c.origin,
                    mode: c.mode,
                    turn: c.turn,
                    damage,
                    kills: damage >= i32::from(c.hp),
                    tracked_hp: Some(c.hp),
                    self_damage: c.strike.attacker_damage,
                    reply: c.reply.defender_damage,
                    reply_cost: c.reply.attacker_damage,
                    priority: Some(tier),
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
            let def = v.rules().unit(u.kind);
            let forecast = if mode == AttackMode::Ranged
                && def.melee > def.ranged
                && def.supports_attack_mode(AttackMode::Melee)
            {
                AttackMode::Melee
            } else {
                mode
            };
            let Some(mut a) = v.projected_attack(u.id, forecast, plot) else {
                continue;
            };
            if matches!(a.target, CombatTarget::Unit(_)) != priority.is_some() {
                continue;
            }
            a.mode = mode;
            for p in positions {
                let prediction = Prediction::simulate(v, u, a, p.plot, p.turn, priority);
                self.potential_kill |= prediction.damage > i32::from(a.target_hp);
                self.attacks.push(prediction);
            }
            break;
        }
    }
}
