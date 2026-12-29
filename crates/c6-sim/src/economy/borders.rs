//! Automatic annexations use the same influence contest for founding,
//! completed wonders, received envoys and culture.
use super::settlement::{CENT, TICK};
use crate::modifiers::{self, EvalContext};
use c6_core::{CityId, EntityId, PlayerId, PlotId};
use c6_rules::{Channel, CompiledRules, TargetKind};
use c6_state::{GameState, PlayerKind, WorldMut};

const RANGE: i32 = 5;
const MINOR_START: i32 = 5;

pub(crate) fn candidates(r: &CompiledRules, s: &GameState, city: CityId) -> Vec<PlotId> {
    let mut ties = Vec::new();
    let Some(c) = s.cities().get(city) else {
        return ties;
    };
    let Some(player) = s.players().get(c.owner) else {
        return ties;
    };
    let b = s.board();
    let g = b.geometry();
    let visible = |p| {
        b.resource(p)
            .is_some_and(|k| s.sees_resource(player, r.resource(k)))
    };
    let center = g.coord(c.plot);
    let column = i32::from(center.x) - i32::from(center.y) / 2;
    let mut best = i32::MAX;
    // The synchronized draw indexes axial columns, then rows. Wrapped
    // offsets stay in order even on boards narrower than the diameter.
    for dx in -RANGE..=RANGE {
        for dy in (-RANGE).max(-RANGE - dx)..=RANGE.min(RANGE - dx) {
            let y = i32::from(center.y) + dy;
            if !(0..i32::from(g.height())).contains(&y) {
                continue;
            }
            let mut x = column + dx + y / 2;
            if g.wrap_x() {
                x = x.rem_euclid(i32::from(g.width()))
            }
            if !(0..i32::from(g.width())).contains(&x) {
                continue;
            }
            let p = g.plot_at(x as u16, y as u16).unwrap();
            if b.owner(p).is_some() {
                continue;
            }
            let neighbors = || {
                g.neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
            };
            if !neighbors().any(|n| b.city_owner(n) == Some(city) && b.owner(n) == Some(c.owner)) {
                continue;
            }
            let distance = g.distance(c.plot, p) as i32;
            let mut cost = distance * 200;
            if visible(p) {
                if distance <= 3 {
                    cost -= 105
                }
            } else {
                if b.terrain(p).is_water() {
                    cost += 25
                }
                if distance > 3 {
                    cost += 100
                }
            }
            if b.has_camp(p) {
                cost += 100
            } else if b.has_goody(p) || b.improvement(p).is_some() {
                cost -= 5
            }
            if b.natural_wonder(p).is_some() {
                cost -= 105
            }
            let output = super::plot_yields(r, s, p, Some(c.owner));
            cost -= [
                output.food,
                output.production,
                output.gold,
                output.science,
                output.culture,
                output.faith,
            ]
            .into_iter()
            .map(|y| y / 100)
            .sum::<i32>();
            let mut near_wonder = false;
            for n in neighbors().filter(|&n| b.owner(n).is_none()) {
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
                ties.clear();
            }
            if cost == best {
                ties.push(p)
            }
        }
    }
    ties
}

fn pick(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) -> Option<PlotId> {
    let ties = candidates(r, w.state(), city);
    (!ties.is_empty()).then(|| ties[w.gameplay_rng().draw_index(ties.len())])
}

/// Culture::AnnexPlot resets jobs before reporting each acquisition, even
/// within a ring. The former city acts after the new one. Territory transfer
/// drops the old plot from the worker indexes, so keep its previous count.
pub(crate) fn annex(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, p: PlotId) {
    use c6_state::delta::CityPlotChange;
    let s = w.state();
    let former = s
        .board()
        .city_owner(p)
        .and_then(|id| s.cities().get(id))
        .map(|c| (c.id, super::citizens::ordinary(c, p)));
    let donor = former.filter(|_| {
        s.board()
            .improvement(p)
            .is_some_and(|k| r.improvement(k).renewable_power > 0)
            && s.board().improvement_power_sources(p) > 0
    });
    crate::climate::coast::claim(r, w, city, p);
    crate::world::activate_annexed_plot(r, w, p);
    super::reassign_citizens(r, w, city);
    w.report_city_plot(city, p, CityPlotChange::Acquired);
    // Culture::AnnexPlot signals after the recipient's worker pass and
    // before the donor's. OnPlotAnnexed destroys the previous modifier
    // owner before attaching the recipient's effects.
    if let Some((other, _)) = donor {
        super::power::free_source_changed(r, w, other);
    }
    if w.state()
        .board()
        .improvement(p)
        .is_some_and(|k| r.improvement(k).renewable_power > 0)
    {
        w.reattach_improvement_power(p);
        super::power::free_source_changed(r, w, city);
    }
    if let Some((other, previous)) = former {
        super::citizens::reassign_after_change(r, w, other, p, previous);
        w.report_city_plot(other, p, CityPlotChange::Released);
    }
}

pub(crate) fn acquire(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, count: u32) {
    for _ in 0..count {
        let Some(p) = pick(r, w, city) else { break };
        annex(r, w, city, p);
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
    pub(crate) fn restore(self, r: &CompiledRules, w: &mut WorldMut<'_>, city_transfer: bool) {
        let Self {
            plot,
            kind,
            pillaged,
        } = self;
        let Some(owner) = w.state().board().owner(plot) else {
            return;
        };
        if !super::may_retain_improvement(r, w.state(), owner, kind) {
            return;
        }
        w.set_improvement(plot, kind);
        // Culture bombs construct the captured site before restoring
        // damage. Both changes precede the recipient's final worker pass.
        if !city_transfer {
            super::site_supply_changed(r, w, plot);
        }
        crate::progression::improvement_signal(r, w, plot, city_transfer);
        if pillaged {
            w.damage_improvement_with_rules(r, plot);
            if !city_transfer {
                super::site_supply_changed(r, w, plot);
            }
        }
    }
}

pub(crate) fn founding(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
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
        annex(r, w, city, p);
    }
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let kind = s.players().get(owner).unwrap().kind;
    let target = match kind {
        PlayerKind::Major => {
            6 + i32::from(s.start_era().opening().extra_tiles)
                + modifiers::sum_i32(
                    r,
                    s,
                    TargetKind::Player,
                    Channel::FoundingTiles,
                    &EvalContext::for_player(owner),
                )
                .max(0)
        }
        PlayerKind::CityState => MINOR_START,
        _ => return,
    };
    let missing = target.saturating_sub(c.plots_acquired);
    acquire(r, w, city, missing.max(0) as u32);
    if kind == PlayerKind::CityState {
        let most = w.state().most_envoys(owner);
        if most > 0 {
            grant(r, w, city, most);
        }
    }
}

/// The highest effective delegation determines the entitlement. Territory
/// stolen by another city reduces the net count for the next grant.
pub(crate) fn influence(r: &CompiledRules, w: &mut WorldMut<'_>, minor: PlayerId) {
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
        grant(r, w, city, most);
    }
}

fn grant(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, most: i32) {
    if let Some(c) = w.state().cities().get(city) {
        let n = MINOR_START + most - c.plots_acquired;
        acquire(r, w, city, n.max(0) as u32);
    }
}

fn remaining(s: &GameState, c: &c6_state::City) -> i64 {
    let cost = super::border_culture_cost_at_speed(c.culture_border_count, s.game_speed());
    (i64::from(cost) - i64::from(c.culture_stored)) * CENT - i64::from(c.culture_fraction)
}

/// City::Culture::GetTurnsLeft uses the raw city yield, even when
/// DoBorderExpansion applies a separate expansion bonus. No RNG is drawn.
pub fn border_turns(r: &CompiledRules, s: &GameState, city: CityId) -> Option<u32> {
    let c = s.cities().get(city)?;
    let rate = super::opening_yields(&mut modifiers::YieldBatch::new(r, s), city)
        .income
        .culture
        * TICK;
    (rate > 0).then(|| ((remaining(s, c).max(1) + rate - 1) / rate) as u32)
}

pub(super) fn activate(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    owner: PlayerId,
    culture: i64,
    turn: super::production::CityTurn,
) -> Option<()> {
    let forecast = matches!(turn, super::production::CityTurn::Forecast { .. });
    let s = w.state();
    if s.congress()
        .outcome(c6_state::congress::Target::Borders(owner))
        == Some(false)
    {
        return Some(());
    }
    if s.players()
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        let pct = modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            Channel::BorderGrowthPercent,
            &EvalContext::for_city(owner, city),
        );
        let c = s.cities().get(city).unwrap();
        let gain = (culture * i64::from(100 + pct) / 100) * TICK;
        let excess = gain - remaining(s, c);
        let stored = if excess >= 0 {
            excess
        } else {
            i64::from(c.culture_stored) * CENT + i64::from(c.culture_fraction) + gain
        };
        // A cached site is an owner observation. Check sight before
        // testing whether a rival has taken it. Drawing a replacement
        // or projecting new sight would require private information.
        let mut preview = c.next_culture_plot;
        if excess >= 0 {
            if forecast {
                let plot = preview?;
                if !s.players().get(owner)?.visible.contains(plot.index()) {
                    return None;
                }
            }
            preview = preview.filter(|&p| s.board().owner(p).is_none());
            if forecast && preview.is_none() {
                return None;
            }
        }
        w.edit_city(city, |c| {
            c.culture_stored = stored.div_euclid(CENT) as i32;
            c.culture_fraction = stored.rem_euclid(CENT) as u8;
        });
        if excess >= 0
            && let Some(p) = preview.or_else(|| pick(r, w, city))
        {
            annex(r, w, city, p);
            w.edit_city(city, |c| {
                c.culture_border_count = c.culture_border_count.saturating_add(1)
            });
        }
    }
    // The next random preview only matters on a subsequent turn.
    if forecast {
        return Some(());
    }
    // Even civilization levels unable to expand culturally draw a preview.
    let next = pick(r, w, city);
    w.edit_city(city, |c| c.next_culture_plot = next);
    Some(())
}

/// Economic::Manager receives the city-transfer signal before ownership
/// changes. Its radius-three scan includes other cities' plots and treats
/// even a pillaged Industry of the recipient as a duplicate.
pub(crate) fn remove_duplicate_industries(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    recipient: PlayerId,
) {
    let Some(mode) = &r.industry else { return };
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
        w.remove_improvement(r, p);
        super::site_supply_changed(r, w, p);
    }
}
