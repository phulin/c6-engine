//! Planning::Manager initializes one planner per unit at activation.
//! A declaration of war reruns only those planners. No routes, assignments
//! or occupants belong here. Those are chosen when a controller acts.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct Plans(Vec<Source>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    id: UnitId,
    recruits: Vec<(UnitId, PlotId)>,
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
            kills: a.forecast.defender_damage >= i32::from(a.target_hp),
            self_damage: a.forecast.attacker_damage,
            reply: counter.map_or(0, |c| c.defender_damage),
            reply_cost: counter.map_or(0, |c| c.attacker_damage),
            priority,
        })
    }
}

impl Plans {
    pub(super) fn attacks(&self, id: UnitId) -> &[Prediction] {
        self.0
            .iter()
            .find(|s| s.id == id)
            .map_or(&[], |s| s.attacks.as_slice())
    }

    pub(super) fn recruits(&self, id: UnitId, target: UnitId, plot: PlotId) -> bool {
        self.0
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| s.recruits.contains(&(target, plot)))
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
            self.0 = v
                .owned_units()
                .filter(|(_, u)| {
                    let d = v.rules().unit(u.kind);
                    d.is_combat() && d.domain != Domain::Air
                })
                .map(|(id, _)| Source {
                    id,
                    recruits: Vec::new(),
                    attacks: Vec::new(),
                })
                .collect();
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        for source in &mut self.0 {
            source.attacks.clear();
            source.recruits.clear();
            let Some(u) = v.own_unit(source.id) else {
                continue;
            };
            let def = v.rules().unit(u.kind);
            let range = occupation::weapon_range(v, u);
            let radius = 2 * (v.movement_allowance(u.id).unwrap().q8() / 256) + range;
            for e in &targets.enemies {
                let d = v.rules().unit(e.kind);
                if !d.on_primary_layer() {
                    continue;
                }
                if (d.is_combat() || support::is_support(v, e.kind))
                    && q.planner_can_reach(u.id, e.plot, 2, range, def.ranged != 0)
                {
                    source.recruits.push((e.id, e.plot));
                }
                if v.distance(u.plot, e.plot) > radius {
                    continue;
                }
                if !d.is_combat() {
                    if targets.single_primary_target(v, e) {
                        for p in q.candidate_positions(u.id, AttackMode::Melee, e.plot, true) {
                            source.attacks.push(Prediction {
                                target: CombatTarget::Unit(e.id),
                                target_plot: e.plot,
                                mode: AttackMode::Melee,
                                origin: p.plot,
                                turn: p.turn,
                                damage: 150,
                                kills: true,
                                self_damage: 0,
                                reply: 0,
                                reply_cost: 0,
                                priority: Some(Priority::Capture),
                            });
                        }
                    }
                    continue;
                }
                if v.visible_field_target(e.plot) != Some(CombatTarget::Unit(e.id)) {
                    continue;
                }
                if let Some(t) = v.visible_threat(e.id) {
                    source.project(v, &mut q, u, e.plot, Some(priority(v, targets, t)));
                }
            }
            for &plot in sites {
                if v.distance(u.plot, plot) <= radius {
                    source.project(v, &mut q, u, plot, None);
                }
            }
        }
        *scratch = q.into_scratch(None);
    }
}
impl Source {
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
                    self.attacks.push(prediction);
                }
            }
        }
    }
}
