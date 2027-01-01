//! Automatic annexations use the same influence contest for founding,
//! completed wonders, received envoys and culture.
use crate::WorldMut;
use crate::modifiers::Evaluation;
use crate::state::{GameState, PlayerKind};
use c6_core::{BitMask128, CityId, EntityId, PlayerId, PlotId};
use c6_core::{
    Precise,
    fixed::{CENT, TICK},
};
use c6_rules::{Channel, CompiledRules, TargetKind};

const RANGE: i32 = 5;
const MINOR_START: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    plot: PlotId,
    order: u8,
    minimum: i32,
    cost: [i32; 2],
}

// The draw indexes axial columns, then rows. A narrow wrapped board can
// have multiple offsets for one plot, each with the same shortest distance.
pub(crate) fn update(s: &GameState, city: CityId, plot: PlotId, frontier: &mut Vec<Candidate>) {
    frontier.retain(|c| c.plot != plot);
    let b = s.board();
    if b.owner(plot).is_some() {
        return;
    }
    let Some(c) = s.cities().get(city) else {
        return;
    };
    let g = b.geometry();
    let distance = g.distance(c.plot, plot) as i32;
    if distance > RANGE
        || !g
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(|n| b.city_owner(n) == Some(city) && b.owner(n) == Some(c.owner))
    {
        return;
    }
    let origin = g.coord(c.plot);
    let at = g.coord(plot);
    let dy = i32::from(at.y) - i32::from(origin.y);
    let mut dx =
        i32::from(at.x) - i32::from(at.y) / 2 - i32::from(origin.x) + i32::from(origin.y) / 2;
    let min = (-RANGE).max(-RANGE - dy);
    let max = RANGE.min(RANGE - dy);
    let width = i32::from(g.width());
    if g.wrap_x() {
        dx = min + (dx - min).rem_euclid(width);
    }
    // Keep both prices. Seeing a resource replaces the water and outer
    // ring penalties, even beyond the working radius.
    let [plain, revealed] = super::yields::border_scores(s, plot);
    let base = distance * 200 - 105 * i32::from(b.natural_wonder(plot).is_some());
    let cost = [
        base - plain + 25 * i32::from(b.terrain(plot).is_water()) + 100 * i32::from(distance > 3),
        base - revealed - 105 * i32::from(distance <= 3),
    ];
    // An improvement can subtract five, six neighbors two apiece,
    // and a nearby wonder one more. Resource visibility can change.
    let minimum = if b.resource(plot).is_some() {
        cost[0].min(cost[1])
    } else {
        cost[0]
    }
    .saturating_sub(18);
    let index = frontier.partition_point(|e| e.minimum < minimum);
    while (min..=max).contains(&dx) {
        let order = ((dx + RANGE) * (2 * RANGE + 1) + dy + RANGE) as u8;
        frontier.insert(
            index,
            Candidate {
                plot,
                order,
                minimum,
                cost,
            },
        );
        if !g.wrap_x() {
            break;
        }
        dx += width;
    }
}

fn pick(w: &mut WorldMut<'_>, city: CityId) -> Option<PlotId> {
    let s = w.state();
    let c = s.cities().get(city)?;
    let visibility = s.resource_visibility(c.owner)?;
    let b = s.board();
    let g = b.geometry();
    let visible = |p| {
        b.resource(p)
            .is_some_and(|k| visibility.sees_resource(s.rules().resource(k)))
    };
    // The eleven-by-eleven axial window fits in 128 bits. Score the
    // cheapest candidates first but draw in the original offset order.
    let mut ties = BitMask128::EMPTY;
    let mut best = i32::MAX;
    let mut first = PlotId::NONE;
    for candidate in &s.derived().frontiers[city.index()] {
        if candidate.minimum > best {
            break;
        }
        let p = candidate.plot;
        let mut cost = candidate.cost[usize::from(visible(p))];
        if b.has_camp(p) {
            cost += 100
        } else if b.has_goody(p) || b.improvement(p).is_some() {
            cost -= 5
        }
        // At most two points per neighbor and one more for proximity.
        if cost.saturating_sub(13) > best {
            continue;
        }
        let mut near_wonder = false;
        for n in g
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter(|&n| b.owner(n).is_none())
        {
            if visible(n) {
                cost -= 1
            }
            if b.natural_wonder(n).is_some() {
                cost -= 1;
                near_wonder |= g.distance(c.plot, n) < 4;
            }
        }
        cost -= i32::from(near_wonder);
        if cost < best {
            best = cost;
            first = p;
            ties = BitMask128::EMPTY;
        }
        if cost == best {
            ties.insert(candidate.order as usize);
        }
    }
    if ties.is_empty() {
        return None;
    }
    let count = ties.count() as usize;
    let draw = w.draw_gameplay_index(count);
    if count == 1 {
        return Some(first);
    }
    let order = ties.iter_ones().nth(draw)? as u8;
    w.state().derived().frontiers[city.index()]
        .iter()
        .find(|e| e.order == order)
        .map(|e| e.plot)
}

/// Culture::AnnexPlot resets jobs before reporting each acquisition, even
/// within a ring. The former city acts after the new one. Territory transfer
/// drops the old plot from the worker indexes, so keep its previous count.
pub fn annex(w: &mut WorldMut<'_>, city: CityId, p: PlotId) {
    let r = w.rules();
    let s = w.state();
    let former = s
        .board()
        .city_owner(p)
        .and_then(|id| s.cities().get(id))
        .map(|c| c.id);
    let donor = former.filter(|_| {
        s.board()
            .improvement(p)
            .is_some_and(|k| r.improvement(k).renewable_power > 0)
            && s.board().improvement_power_sources(p) > 0
    });
    crate::climate::coast::claim(w, city, p);
    crate::world::activate_annexed_plot(w, p);
    super::reassign_citizens(w, city);
    // Culture::AnnexPlot signals after the recipient's worker pass and
    // before the donor's. OnPlotAnnexed destroys the previous modifier
    // owner before attaching the recipient's effects.
    if let Some(other) = donor {
        super::power::free_source_changed(w, other);
    }
    if w.state()
        .board()
        .improvement(p)
        .is_some_and(|k| r.improvement(k).renewable_power > 0)
    {
        w.reattach_improvement_power(p);
        super::power::free_source_changed(w, city);
    }
    if let Some(other) = former.filter(|&other| other != city) {
        w.lose_acquired_plot(other);
        super::citizens::reassign_citizens(w, other);
    }
}

pub(crate) fn acquire(w: &mut WorldMut<'_>, city: CityId, count: u32) {
    for _ in 0..count {
        let Some(p) = pick(w, city) else { break };
        annex(w, city, p);
    }
}

/// Snapshot the previous owner's sites before the city is destroyed.
/// Foreign construction is cleared separately when the plots change hands.
pub(crate) fn take_improvements(w: &mut WorldMut<'_>, city: CityId) -> Vec<FormerImprovement> {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let mut sites: Vec<_> = c
        .territory
        .iter()
        .filter(|&&p| s.board().improvement_owner(p) == Some(c.owner))
        .filter_map(|&p| FormerImprovement::at(s, p))
        .collect();
    sites.sort_unstable_by_key(|site| std::cmp::Reverse(site.plot));
    for site in &sites {
        w.set_improvement(site.plot, c6_core::ImprovementKind::NONE);
    }
    sites
}

pub(crate) struct FormerImprovement {
    plot: PlotId,
    kind: c6_core::ImprovementKind,
    pillaged: bool,
}

impl FormerImprovement {
    pub(crate) fn airstrip(&self, r: &CompiledRules) -> Option<PlotId> {
        (r.improvement(self.kind).air_slots > 0).then_some(self.plot)
    }

    pub(super) fn at(s: &GameState, plot: PlotId) -> Option<Self> {
        let b = s.board();
        Some(Self {
            plot,
            kind: b.improvement(plot)?,
            pillaged: b.is_improvement_pillaged(plot),
        })
    }

    /// City transfers and culture bombs use the trait-only eligibility
    /// check. Normal annexation instead checks capturability.
    pub(crate) fn restore(self, w: &mut WorldMut<'_>, city_transfer: bool) {
        let Self {
            plot,
            kind,
            pillaged,
        } = self;
        let Some(owner) = w.state().board().owner(plot) else {
            return;
        };
        if !super::may_retain_improvement(w.state(), owner, kind) {
            return;
        }
        w.set_improvement(plot, kind);
        // Both transfers and culture bombs connect each extractor as
        // it returns. A later amenity improvement or restored religion
        // does not by itself rank the cities again.
        super::site_supply_changed(w, plot);
        crate::progression::improvement_signal(w, plot, city_transfer);
        if pillaged {
            w.damage_improvement(plot);
            super::site_supply_changed(w, plot);
        }
    }
}

pub(crate) fn founding(w: &mut WorldMut<'_>, city: CityId) {
    let c = w.state().cities().get(city).unwrap();
    let owner = c.owner;
    let ring: Vec<_> = w
        .state()
        .board()
        .geometry()
        .neighborhood(c.plot, 1)
        .skip(1)
        .collect();
    // IterateRing visits the six corners in translation order. Even a
    // civilization with zero starting tiles takes eligible neighbors.
    for p in ring {
        let board = w.state().board();
        if board.owner(p).is_some() && (board.owner(p) != Some(owner) || board.has_structure(p)) {
            continue;
        }
        annex(w, city, p);
    }
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let kind = s.players().get(owner).unwrap().kind;
    let target = match kind {
        PlayerKind::Major => {
            6 + i32::from(s.start_era().opening().extra_tiles)
                + Evaluation::for_player(s, owner)
                    .sum_i32(TargetKind::Player, Channel::FoundingTiles)
                    .max(0)
        }
        PlayerKind::CityState => MINOR_START,
        _ => return,
    };
    let missing = target.saturating_sub(c.plots_acquired);
    acquire(w, city, missing.max(0) as u32);
    if kind == PlayerKind::CityState {
        let most = w.state().most_envoys(owner);
        if most > 0 {
            grant(w, city, most);
        }
    }
}

/// The highest effective delegation determines the entitlement. Territory
/// stolen by another city reduces the net count for the next grant.
pub(crate) fn influence(w: &mut WorldMut<'_>, minor: PlayerId) {
    let s = w.state();
    let Some(p) = s
        .players()
        .get(minor)
        .filter(|p| p.kind == PlayerKind::CityState)
    else {
        return;
    };
    let most = s.most_envoys(minor);
    if most <= 0 {
        return;
    }
    for city in p.cities.clone() {
        grant(w, city, most);
    }
}

fn grant(w: &mut WorldMut<'_>, city: CityId, most: i32) {
    if let Some(c) = w.state().cities().get(city) {
        let n = MINOR_START + most - c.plots_acquired;
        acquire(w, city, n.max(0) as u32);
    }
}

fn remaining(s: &GameState, c: &crate::state::City) -> i64 {
    let cost = super::border_culture_cost_at_speed(c.culture_border_count, s.game_speed());
    (i64::from(cost) - i64::from(c.culture_stored)) * CENT - i64::from(c.culture_fraction)
}

/// City::Culture::GetTurnsLeft uses the raw city yield, even when
/// DoBorderExpansion applies a separate expansion bonus. No RNG is drawn.
pub fn border_turns(s: &GameState, city: CityId) -> Option<u32> {
    let c = s.cities().get(city)?;
    let rate = super::opening_yields(s, city).income.culture * TICK;
    (rate > 0).then(|| ((remaining(s, c).max(1) + rate - 1) / rate) as u32)
}

pub(super) fn activate(w: &mut WorldMut<'_>, city: CityId, owner: PlayerId, culture: i64) {
    let s = w.state();
    if s.congress()
        .outcome(crate::state::congress::Target::Borders(owner))
        == Some(false)
    {
        return;
    }
    if s.players()
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        let pct =
            Evaluation::for_city(s, city).sum_i32(TargetKind::City, Channel::BorderGrowthPercent);
        let c = s.cities().get(city).unwrap();
        let gain = (culture * i64::from(100 + pct) / 100) * TICK;
        let excess = gain - remaining(s, c);
        let stored = if excess >= 0 {
            excess
        } else {
            Precise::from_parts(c.culture_stored, c.culture_fraction).0 + gain
        };
        let preview = c
            .next_culture_plot
            .filter(|&p| s.board().owner(p).is_none());
        let (stored, fraction) = Precise(stored).parts_i32();
        w.set_city_culture(city, stored, fraction);
        if excess >= 0
            && let Some(p) = preview.or_else(|| pick(w, city))
        {
            annex(w, city, p);
            w.add_city_border_count(city);
        }
    }
    // Even civilization levels unable to expand culturally draw a preview.
    let next = pick(w, city);
    w.set_city_next_culture_plot(city, next);
}

/// Economic::Manager receives the city-transfer signal before ownership
/// changes. Its radius-three scan includes other cities' plots and treats
/// even a pillaged Industry of the recipient as a duplicate.
pub(crate) fn remove_duplicate_industries(w: &mut WorldMut<'_>, city: CityId, recipient: PlayerId) {
    let Some(mode) = &w.rules().industry else {
        return;
    };
    let s = w.state();
    let b = s.board();
    let Some(player) = s.players().get(recipient) else {
        return;
    };
    let mut known = c6_core::BitMask64::EMPTY;
    for c in player.cities.iter().filter_map(|&id| s.cities().get(id)) {
        for &p in &c.territory {
            if b.improvement(p) == Some(mode.kind)
                && let Some(k) = b.resource(p)
            {
                known.insert(k.index());
            }
        }
    }
    let center = s.cities().get(city).unwrap().plot;
    let duplicates: Vec<_> = b
        .geometry()
        .neighborhood(center, super::CITY_WORK_RADIUS as u16)
        .filter(|&p| {
            b.owner(p) != Some(recipient)
                && b.improvement(p) == Some(mode.kind)
                && b.resource(p).is_some_and(|k| known.contains(k.index()))
        })
        .collect();
    for p in duplicates {
        w.remove_improvement(p);
        super::site_supply_changed(w, p);
    }
}

#[test]
fn frontier_keeps_wrapped_ties_and_tracks_neighbor_claims_and_yields() {
    use crate::state::{Board, City};
    use c6_rules::Terrain;
    let mut state = GameState::new(
        Board::new(5, 11, true, Terrain::Grassland),
        Default::default(),
    );
    let mut rt = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut rt);
    let owner = w.add_player(
        String::new(),
        PlayerKind::Major,
        c6_core::GovernmentKind::Chiefdom,
    );
    let [center, neighbor, outer] = [25, 26, 27].map(PlotId::new);
    let city = w.insert_city(City::new(owner, center, 1));
    w.claim_plot_for_city(city, center);
    let check = |s: &GameState| {
        let b = s.board();
        let g = b.geometry();
        let mut expected = Vec::new();
        for dx in -RANGE..=RANGE {
            for dy in (-RANGE).max(-RANGE - dx)..=RANGE.min(RANGE - dx) {
                let y = 5 + dy;
                let x = (-2 + dx + y / 2).rem_euclid(5);
                let p = g.plot_at(x as u16, y as u16).unwrap();
                if b.owner(p).is_none()
                    && g.neighbors_raw(p)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                        .any(|n| b.city_owner(n) == Some(city))
                {
                    let [plain, revealed] = super::yields::border_scores(s, p);
                    let distance = g.distance(center, p) as i32;
                    let base = 200 * distance;
                    let costs = if distance <= 3 {
                        [base - plain, base - revealed - 105]
                    } else {
                        [base - plain + 100, base - revealed]
                    };
                    expected.push((p, costs));
                }
            }
        }
        let mut frontier = s.derived().frontiers[city.index()].clone();
        assert!(frontier.is_sorted_by_key(|c| c.minimum));
        frontier.sort_by_key(|c| c.order);
        let actual: Vec<_> = frontier.iter().map(|c| (c.plot, c.cost)).collect();
        assert_eq!(actual, expected);
    };
    check(w.state());
    w.claim_plot_for_city(city, neighbor);
    w.set_terrain(outer, Terrain::Plains, true);
    check(w.state());
    let second = w.insert_city(City::new(owner, PlotId::new(28), 1));
    w.transfer_territory(second, neighbor);
    check(w.state());
}
