//! OperationTeam's contact radius and Operation Attack Units' target
//! radius are separate tests. Only the latter uses remaining movement.
use super::*;
use crate::npc::staging::{Hex, dot};
use c6_core::{CityId, TribeId};

/// An operation retains its team through the approach, fighting and return
/// phases. A later operation at the same camp starts with new recruits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Team {
    Tribe(TribeId, CityId, u64),
    Independent(u64),
    Assault(CityId, CityId),
}

impl Team {
    fn of(order: &TacticalOrder<'_>) -> Option<Self> {
        match *order {
            RaidCity {
                tribe,
                target_city,
                sequence,
                ..
            } => Some(Self::Tribe(tribe, target_city, sequence)),
            CityAssault(f) => Some(Self::Assault(f.home, f.proposal.target)),
            FreeCityAssault { incident, .. } => Some(Self::Independent(incident)),
            _ => None,
        }
    }
}

/// Military::UpdateOps records contacts and threatened members before
/// executing orders. A subsequent move changes neither assessment.
/// New recruits bypass the contact gate and have no prior exposure.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct BattleLines {
    war_starts: u32,
    pub(super) plans: attacks::Plans,
    targets: Vec<(UnitId, PlayerId)>,
    districts: Vec<(CombatTarget, PlayerId)>,
    quiet: Vec<Team>,
    endangered: Vec<(TribeId, UnitId)>,
}

impl BattleLines {
    pub(super) fn targeted(&self, v: &PlayerView<'_>, id: UnitId) -> bool {
        self.targets
            .iter()
            .find(|(unit, _)| *unit == id)
            .is_some_and(|&(_, owner)| v.npc_threat(id).is_some_and(|t| t.unit.owner == owner))
    }
    pub(super) fn retain_targets(&self, v: &PlayerView<'_>, shots: &mut Vec<attacks::Shot>) {
        shots.retain(|s| !matches!(s.target, CombatTarget::Unit(id) if !self.targeted(v, id)));
    }

    pub(super) fn collected(&self, v: &PlayerView<'_>, target: CombatTarget, plot: PlotId) -> bool {
        match target {
            CombatTarget::Unit(id) => self.targeted(v, id),
            _ => v
                .remembered_plot(plot)
                .and_then(|m| m.owner())
                .is_some_and(|owner| self.districts.contains(&(target, owner))),
        }
    }
}
impl MinorSeat {
    pub(in crate::npc) fn retain_planners(&mut self, v: &PlayerView<'_>) {
        self.activation.battle.plans.retain_sources(v);
    }
    pub(in crate::npc) fn deactivate_planners(&mut self) {
        self.activation.battle.plans = Default::default();
    }

    pub(in crate::npc) fn war_started(&self, v: &PlayerView<'_>) -> bool {
        self.activation.battle.war_starts != v.war_starts()
    }

    // Targets::RevealedPlot updates district knowledge only. A move
    // changes legal positions and sight but cannot add operation targets.
    pub(in crate::npc) fn collect_operation_targets(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
        opening: bool,
    ) {
        targets.observe(v);
        let lines = &mut self.activation.battle;
        lines.war_starts = v.war_starts();
        lines.targets.clear();
        lines.quiet.clear();
        lines.endangered.clear();
        lines.districts.clear();
        let released = v.player().kind != c6_sim::state::PlayerKind::Barbarian || v.turn() >= 1;
        lines.targets.extend(targets.enemies.iter().filter_map(|e| {
            if !released
                && v.remembered_plot(e.plot)?
                    .owner()
                    .is_some_and(|o| o != v.actor())
            {
                return None;
            }
            let d = v.rules().unit(e.kind);
            if !d.on_primary_layer() {
                return v
                    .visible_occupation_target(e.id)
                    .filter(|&action| attacks::occupation::exposed(v, targets, e.plot, action))
                    .map(|_| (e.id, e.owner));
            }
            (d.on_primary_layer()
                && if d.is_combat() {
                    !v.is_visible(e.plot)
                        || v.visible_field_target(e.plot) == Some(CombatTarget::Unit(e.id))
                } else {
                    targets.single_primary_target(v, e)
                })
            .then_some((e.id, e.owner))
        }));
        let mut sites = Vec::new();
        if released {
            for index in v.player().discovered.iter_ones() {
                let plot = PlotId::new(index as _);
                if let Some(m) = v.remembered_plot(plot)
                    && m.district_kind.is_some()
                    && let Some(owner) = m.owner()
                    && v.is_at_war(owner)
                    && let Some(site) = v.assault_site(plot)
                {
                    lines.districts.push((site.target, owner));
                    sites.push(plot);
                }
            }
        }
        lines.plans.prepare(v, targets, scratch, opening, &sites);
    }
}
impl BattleLines {
    pub(super) fn engaged(&self, order: &TacticalOrder<'_>) -> bool {
        Team::of(order).is_none_or(|team| !self.quiet.contains(&team))
    }
    pub(super) fn escort_endangered(&self, unit: UnitId) -> bool {
        self.endangered(TribeId::NONE, unit)
    }
    pub(super) fn endangered(&self, tribe: TribeId, unit: UnitId) -> bool {
        self.endangered.contains(&(tribe, unit))
    }
}

impl MinorSeat {
    /// WarUpdateOps reassesses continuing operations from the new target
    /// list. A first meeting with a permanently hostile seat skips this.
    pub(in crate::npc) fn find_battle_lines(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) {
        let lines = &mut self.activation.battle;
        let mut queries = None;
        for order in TacticalOrder::groups(v, &self.operations) {
            let Some(team) = Team::of(&order) else {
                continue;
            };
            let members = match order {
                RaidCity { tribe, units, .. }
                    if v.own_tribe(tribe)
                        .is_some_and(|t| t.last_recruit != Some(v.turn())) =>
                {
                    units
                }
                CityAssault(f) => f.units.as_slice(),
                FreeCityAssault {
                    home_city, units, ..
                } if v
                    .own_city(home_city)
                    .and_then(|c| c.identity.independent.as_deref())
                    .and_then(|f| f.retaliation.as_ref())
                    .is_some_and(|r| r.deployed) =>
                {
                    units
                }
                _ => continue,
            };
            targets.observe(v);
            let mut contact = false;
            for u in members.iter().filter_map(|&id| v.own_unit(id)) {
                if matches!(
                    TacticalOrder::for_unit(v, &self.operations, u.id),
                    Some(Scout { .. })
                ) || !in_area(v, targets, u)
                {
                    continue;
                }
                contact = true;
                let Team::Tribe(tribe, ..) = team else { break };
                if v.rules().unit(u.kind).bombard == 0
                    && protection::endangered(
                        v,
                        targets,
                        u,
                        queries.get_or_insert_with(|| v.spatial_queries(std::mem::take(scratch))),
                    )
                {
                    lines.endangered.push((tribe, u.id));
                }
            }
            if !contact {
                lines.quiet.push(team);
            }
        }
        // A captive escort belongs to the pair independently of its
        // tribe. Newly stolen civilians join after this assessment.
        for event in v.own_barbarian_captures() {
            let Some(guard) = v.own_unit(event.captor) else {
                continue;
            };
            if !v
                .formation_members(guard.id)
                .is_some_and(|mut ids| ids.any(|id| id == event.civilian))
                || v.rules().unit(guard.kind).domain != Domain::Land
                || v.rules().unit(guard.kind).bombard > 0
            {
                continue;
            }
            targets.observe(v);
            if in_area(v, targets, guard)
                && protection::endangered(
                    v,
                    targets,
                    guard,
                    queries.get_or_insert_with(|| v.spatial_queries(std::mem::take(scratch))),
                )
            {
                lines.endangered.push((TribeId::NONE, guard.id));
            }
        }
        if let Some(q) = queries {
            *scratch = q.into_scratch(None);
        }
    }
}

pub(super) fn horizon(v: &PlayerView<'_>, u: &Unit) -> u32 {
    2 * v.base_moves(u.id).expect("own operation member")
}

pub(super) fn in_area(v: &PlayerView<'_>, targets: &Targets, u: &Unit) -> bool {
    contacts(v, targets, u, |_, _| true)
}

fn contacts(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    mut visit: impl FnMut(PlotId, Option<UnitId>) -> bool,
) -> bool {
    let radius = horizon(v, u);
    if targets.enemies.iter().any(|e| {
        if v.distance(u.plot, e.plot) > radius {
            return false;
        }
        let d = v.rules().unit(e.kind);
        if !d.on_primary_layer() {
            return v
                .visible_occupation_target(e.id)
                .is_some_and(|action| attacks::occupation::exposed(v, targets, e.plot, action))
                && visit(e.plot, Some(e.id));
        }
        (if d.is_combat() {
            !v.is_visible(e.plot)
                || v.visible_target(AttackMode::Melee, e.plot) == Some(CombatTarget::Unit(e.id))
        } else {
            targets.single_primary_target(v, e)
        }) && visit(e.plot, Some(e.id))
    }) {
        return true;
    }
    v.plots_within(u.plot, radius).any(|(p, _)| {
        if targets.foreign_religious.contains(&p)
            && !targets.traders.contains(&p)
            && !targets.foreign_primary.contains(&p)
            && targets.lone_foreign(v, p, c6_rules::UnitDef::RELIGIOUS)
            && let Some(id) = v.foreign_missionary(p)
            && visit(p, Some(id))
        {
            return true;
        }
        let Some(m) = v.remembered_plot(p) else {
            return false;
        };
        if m.district_kind.is_none() || !m.owner().is_some_and(|owner| v.is_at_war(owner)) {
            return false;
        }
        let d = v.rules().district(m.district_kind);
        (d.defensible && m.navigation & c6_sim::state::RememberedPlot::NO_GARRISON == 0
            || d.specialty && m.navigation & c6_sim::state::RememberedPlot::DISTRICT_ACTIVE != 0)
            && visit(p, None)
    })
}

/// The XP2 Raid City, Barbarian City Attack and Free Cities Assault rows
/// all set Nearby. It takes precedence even when Along March is also set.
pub(super) fn nearby(v: &PlayerView<'_>, units: &[UnitId], target: PlotId) -> bool {
    units
        .iter()
        .filter_map(|&id| v.own_unit(id))
        .filter(|member| attacks::assault_fighter(v, member))
        .any(|member| v.distance(member.plot, target) <= (member.movement.q8() / 256).max(2))
}

/// FindBattleLinesAgainst counts every enemy once per team, even when
/// unreachable. A friendly member contributes once if any target is in
/// planner reach. Wounds and bombard do not modify either sum.
#[derive(Default)]
pub(super) struct LocalStrength {
    targets: Vec<(PlotId, Option<UnitId>)>,
    pub(super) advantage: i32,
}

impl LocalStrength {
    pub(super) fn observe(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        activation: &Activation,
        u: &Unit,
    ) -> bool {
        let weapon = |id| {
            v.observed_weapon(id, AttackMode::Melee)
                .unwrap_or_default()
                .max(
                    v.observed_weapon(id, AttackMode::Ranged)
                        .unwrap_or_default(),
                )
        };
        let range = v
            .attack_range(u.id, AttackMode::Ranged)
            .or_else(|| v.attack_range(u.id, AttackMode::Bombard))
            .unwrap_or_default();
        let mut counted = false;
        let mut nearby = false;
        contacts(v, targets, u, |p, id| {
            nearby = true;
            if !self.targets.contains(&(p, id)) {
                self.targets.push((p, id));
                self.advantage -= id.map_or_else(
                    || v.assault_site(p).map_or(0, |d| d.strike_strength),
                    weapon,
                );
            }
            if !counted {
                counted = activation.approach(v, u, p, range).is_some();
            }
            false
        });
        if counted {
            self.advantage += weapon(u.id);
        }
        nearby
    }
}

// FindBattleLinesAgainst uses absolute hex coordinates, even at the seam.
fn axial(width: u16, plot: PlotId) -> Hex {
    let i = plot.index() as i32;
    let y = i / i32::from(width);
    (i % i32::from(width) - y / 2, y)
}

pub(super) fn midpoint(
    v: &PlayerView<'_>,
    targets: &Targets,
    members: &[UnitId],
    domain: Domain,
) -> Option<Hex> {
    let mut enemies = Vec::new();
    let mut ours = (0, 0);
    let mut count = 0;
    for u in members
        .iter()
        .filter_map(|&id| v.own_unit(id))
        .filter(|u| v.rules().unit(u.kind).domain == domain)
    {
        let (x, y) = axial(v.map_width(), u.plot);
        ours.0 += x;
        ours.1 += y;
        count += 1;
        contacts(v, targets, u, |p, id| {
            if !enemies.contains(&(p, id)) {
                enemies.push((p, id));
            }
            false
        });
    }
    if enemies.is_empty() {
        return None;
    }
    let n = enemies.len() as u32;
    let (x, y) = enemies
        .into_iter()
        .map(|(p, _)| axial(v.map_width(), p))
        .fold((0, 0), |(x, y), (a, b)| (x + a, y + b));
    // Each side gets equal weight after separately truncating its center.
    // XP2 divides enemy coordinates by the unsigned vector size.
    let mid = |own: i32, other: i32| (own / count).wrapping_add((other as u32 / n) as i32) / 2;
    Some((mid(ours.0, x), mid(ours.1, y)))
}

pub(super) fn ahead(width: u16, (x, y): Hex, goal: PlotId, target: PlotId) -> bool {
    let relative = |plot| {
        let (a, b) = axial(width, plot);
        (a - x, b - y)
    };
    dot(relative(goal), relative(target)) > 0
}

#[test]
fn siege_march_uses_a_strict_forward_half_plane_in_hex_space() {
    // Row two, column five is (4,2). The goal is due east.
    let goal = PlotId::new(29);
    assert!(ahead(10, (4, 2), goal, PlotId::new(26)));
    assert!(!ahead(10, (4, 2), goal, PlotId::new(24)));
    assert!(!ahead(10, (4, 2), goal, PlotId::new(45)));
    assert!(ahead(10, (4, 2), goal, PlotId::new(35)));
}
