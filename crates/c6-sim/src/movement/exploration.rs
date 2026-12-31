//! Fixed human auto-explore operation. The region scan is private to
//! command execution and eligibility. It cannot be used as a map query.
use super::{SpatialQueries, placement, profile::Member};
use crate::state::Unit;
use crate::visibility;
use c6_core::{BitSet, EntityId, PlayerId, PlotId, UnitId};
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

pub fn can_automate_explore(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    let Some(u) = state.units().get(id).filter(|u| u.owner == actor) else {
        return false;
    };
    destination(state, u, &[]).is_some_and(|p| !state.board().has_goody(p))
}

/// Homeland::IsValidExplorerEndTurnPlot. A hostile owner decides
/// immediately, before the occupancy and area checks.
pub(super) fn valid_stop(
    s: &crate::state::GameState,
    player: &crate::state::Player,
    u: &Unit,
    m: &Member,
    current_area: &mut Option<BitSet>,
    p: PlotId,
) -> bool {
    let b = s.board();
    if p == u.plot
        || p.index() >= b.plot_count()
        || !player.discovered.contains(p.index())
        || s.active_storms_at(p, player).next().is_some()
    {
        return false;
    }
    if let Some(owner) = b.owner(p).filter(|&o| o != u.owner) {
        if s.is_at_war(u.owner, owner) {
            return player.kind == crate::state::PlayerKind::Barbarian && s.turn() < 1;
        }
        if !(s.diplomacy().has_open_borders(owner, u.owner)
            || s.diplomacy().get(u.owner, owner).alliance)
        {
            return false;
        }
    }
    if s.units_at(p)
        .filter_map(|id| s.units().get(id))
        .any(|other| s.rules().unit(other.kind).on_primary_layer())
        || b.district(p).is_some() && b.owner(p) != Some(u.owner)
    {
        return false;
    }
    m.can_embark
        || m.domain == Domain::Sea && b.terrain(p).is_water()
        || current_area
            .get_or_insert_with(|| b.area(u.plot))
            .contains(p.index())
}

pub(crate) fn destination(
    state: &crate::state::GameState,
    u: &Unit,
    forbidden: &[PlotId],
) -> Option<PlotId> {
    let r = state.rules();

    let player = state.players().get(u.owner)?;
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
    let mut q = SpatialQueries::new(state, u.owner);
    let danger = q.take_observed_influence();
    if danger[u.plot.index()] != 0 {
        return None;
    }
    let b = state.board();
    let m = Member::resolve(state, u).ok()?;
    let range = visibility::sight_range(state, u);
    let mut current_area = None;
    let mut outlook = Outlook::default();
    for a in q.exploration_reach(u.id, &danger) {
        let p = a.plot;
        if !a.can_stop
            || forbidden.contains(&p)
            || danger[p.index()] != 0
            || !valid_stop(state, player, u, &m, &mut current_area, p)
        {
            continue;
        }
        if b.has_goody(p) {
            return Some(p);
        }
        let (fresh, unseen, road) = visibility::scout_counts(state, player, p, range);
        outlook.consider(p, fresh, unseen, road);
    }
    let (best, fallback) = outlook.choices();
    if best.is_some() || !forbidden.is_empty() {
        return best;
    }
    regional_goal(&mut q, state, u, &m, current_area, forbidden).or(fallback)
}

pub(super) fn regional_goal(
    q: &mut SpatialQueries<'_>,
    state: &crate::state::GameState,
    u: &Unit,
    m: &Member,
    mut current_area: Option<BitSet>,
    forbidden: &[PlotId],
) -> Option<PlotId> {
    let b = state.board();
    let player = state.players().get(u.owner)?;
    // For a segment's first move test exactly one closest plot per
    // region list, breaking ties by map index, before trying the next.
    let labels = b.camp_regions();
    let region = |p: PlotId| labels.get(p.index()).copied().unwrap_or(0);
    let here = region(u.plot);
    let groups = state.exploration_regions(u.owner).into_iter().map(Some);
    for group in std::iter::once(None).chain(groups) {
        if group.is_some_and(|regions| regions.count_ones() == 0) {
            continue;
        }
        let mut closest = None;
        let mut distance = u32::MAX;
        for i in 0..b.plot_count() {
            if player.discovered.contains(i) {
                continue;
            }
            let p = PlotId::from_index(i);
            let in_region = match group {
                Some(regions) => regions.contains(usize::from(region(p))),
                None if here == 0 => current_area
                    .get_or_insert_with(|| b.area(u.plot))
                    .contains(i),
                None => region(p) == here,
            };
            if !in_region {
                continue;
            }
            let dist = b.geometry().distance(u.plot, p);
            if dist >= distance
                || state
                    .units_at(p)
                    .filter_map(|id| state.units().get(id))
                    .any(|other| state.rules().unit(other.kind).on_primary_layer())
                || !(b.is_passable_land(p) || b.is_navigable_water(p))
                || !placement::permitted(state, u, m, p)
            {
                continue;
            }
            closest = Some(p);
            distance = dist;
        }
        if let Some(goal) = closest
            && !forbidden.contains(&goal)
            && q.test_goal(u.id, goal)
        {
            return Some(goal);
        }
    }
    None
}
