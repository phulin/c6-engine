//! Fixed human auto-explore operation. The region scan is private to
//! command execution and eligibility. It cannot be used as a map query.
use super::{SpatialQueries, placement, profile::Member};
use crate::state::{Board, Unit};
use crate::visibility;
use c6_core::{BitSet, EntityId, PlayerId, PlotId, RouteTier, UnitId};
use c6_rules::{Domain, FormationClass};

/// Local comparison common to assigned scouts and the explicit human
/// order. Callers supply only their own projected sight counts.
#[derive(Default)]
pub struct Outlook {
    best: Option<PlotId>,
    fallback: Option<PlotId>,
    unexplored: u32,
    unseen: u32,
    road: bool,
}
impl Outlook {
    pub fn consider(&mut self, plot: PlotId, new: u32, unseen: u32, road: bool) {
        // The first productive road overrides the previous maximum.
        // After that, only a strictly larger count can displace it.
        if (!self.road && road && new > 0) || new > self.unexplored {
            self.best = Some(plot);
            self.unexplored = new;
            self.road |= road;
        }
        if self.fallback.is_none() || unseen > self.unseen {
            self.fallback = Some(plot);
            self.unseen = unseen;
        }
    }
    pub fn choices(self) -> (Option<PlotId>, Option<PlotId>) {
        (self.best, self.fallback)
    }
}

pub(super) fn area(b: &Board, origin: PlotId) -> BitSet {
    let kind = |p| {
        (
            b.terrain(p).is_water(),
            b.is_passable_land(p) || b.is_navigable_water(p),
        )
    };
    let target = kind(origin);
    let mut seen = BitSet::new(b.plot_count());
    seen.insert(origin.index());
    let mut open = vec![origin];
    while let Some(p) = open.pop() {
        for n in b.geometry().neighbors_raw(p) {
            if n.is_some() && !seen.contains(n.index()) && kind(n) == target {
                seen.insert(n.index());
                open.push(n);
            }
        }
    }
    seen
}

pub fn can_automate_explore(world: crate::World<'_>, actor: PlayerId, id: UnitId) -> bool {
    let s = world.state;
    let Some(u) = s.units().get(id).filter(|u| u.owner == actor) else {
        return false;
    };
    destination(world, u, &[]).is_some_and(|p| !s.board().has_goody(p))
}

pub(crate) fn destination(
    world: crate::World<'_>,
    u: &Unit,
    forbidden: &[PlotId],
) -> Option<PlotId> {
    let r = world.rules;
    let s = world.state;
    let rt = world.runtime;
    let player = s.players().get(u.owner)?;
    let d = r.unit(u.kind);
    if player.human_difficulty.is_none()
        || u.moved_into_zoc
        || u.hp <= 0
        || u.escort.is_some()
        || u.can_promote()
        || !matches!(d.domain, Domain::Land | Domain::Sea)
        || !matches!(
            d.formation,
            FormationClass::LandCombat | FormationClass::Naval
        )
    {
        return None;
    }
    let mut q = SpatialQueries::new(r, s, rt, u.owner);
    let danger = q.take_observed_influence();
    if danger[u.plot.index()] != 0 {
        return None;
    }
    let b = s.board();
    let m = Member::resolve(r, s, u).ok()?;
    let mut current_area = None;
    let mut outlook = Outlook::default();
    for a in q.exploration_reach(u.id, &danger) {
        let p = a.plot;
        if !a.can_stop
            || p == u.plot
            || forbidden.contains(&p)
            || !player.discovered.contains(p.index())
            || danger[p.index()] != 0
            || s.active_storms_at(p).next().is_some()
            || rt
                .units_at(p)
                .filter_map(|id| s.units().get(id))
                .any(|other| visibility::sees_unit(r, s, player, other))
        {
            continue;
        }
        if let Some(owner) = b.owner(p).filter(|&o| o != u.owner)
            && (s.is_at_war(u.owner, owner)
                || b.district(p).is_some()
                || !(s.diplomacy().has_open_borders(owner, u.owner)
                    || s.diplomacy().get(u.owner, owner).alliance))
        {
            continue;
        }
        if !m.can_embark
            && !(d.domain == Domain::Sea && b.terrain(p).is_water())
            && !current_area
                .get_or_insert_with(|| area(b, u.plot))
                .contains(p.index())
        {
            continue;
        }
        if b.has_goody(p) {
            return Some(p);
        }
        let (mut fresh, mut unseen, mut road) = (0, 0, false);
        visibility::projected_sight(r, s, u.owner, u.id, p, |tile| {
            if !player.discovered.contains(tile.index()) {
                fresh += 1;
            } else if b.route_tier(tile) != RouteTier::None {
                road = true;
            }
            if !player.visible.contains(tile.index()) {
                unseen += 1;
            }
        });
        outlook.consider(p, fresh, unseen, road);
    }
    let (best, fallback) = outlook.choices();
    if best.is_some() || !forbidden.is_empty() {
        return best;
    }
    regional_goal(&mut q, world, u, &m, current_area).or(fallback)
}

pub(super) fn regional_goal(
    q: &mut SpatialQueries<'_>,
    world: crate::World<'_>,
    u: &Unit,
    m: &Member,
    mut current_area: Option<BitSet>,
) -> Option<PlotId> {
    let r = world.rules;
    let s = world.state;
    let b = s.board();
    let player = s.players().get(u.owner)?;
    // For a segment's first move test exactly one closest plot per
    // region list, breaking ties by map index, before trying the next.
    let labels = b.camp_regions();
    let region = |p: PlotId| labels.get(p.index()).copied().unwrap_or(0);
    let here = region(u.plot);
    let (primary, secondary) = s.exploration_regions(u.owner);
    for pass in 0..4 {
        let group = match pass {
            0 => std::slice::from_ref(&here),
            1 => primary,
            2 => secondary,
            _ => s.known_exploration_regions(u.owner),
        };
        if group.is_empty() {
            continue;
        }
        let mut closest = None;
        let mut distance = u32::MAX;
        for i in 0..b.plot_count() {
            if player.discovered.contains(i) {
                continue;
            }
            let p = PlotId::from_index(i);
            if pass == 0 && here == 0 {
                if !current_area
                    .get_or_insert_with(|| area(b, u.plot))
                    .contains(i)
                {
                    continue;
                }
            } else if !group.contains(&region(p)) {
                continue;
            }
            let dist = b.geometry().distance(u.plot, p);
            if dist >= distance
                || world
                    .runtime
                    .units_at(p)
                    .filter_map(|id| s.units().get(id))
                    .any(|other| {
                        player.kind == crate::state::PlayerKind::Barbarian
                            || visibility::sees_unit(r, s, player, other)
                    })
                || !(b.is_passable_land(p) || b.is_navigable_water(p))
                || !placement::permitted(r, s, u, m, p)
            {
                continue;
            }
            closest = Some(p);
            distance = dist;
        }
        if let Some(goal) = closest
            // TestMoveTo(0) uses ordinary weights and permissions.
&& q.ordered(u.id, goal, super::search::MovementPolicy::MOVE).is_some()
        {
            return Some(goal);
        }
    }
    None
}
