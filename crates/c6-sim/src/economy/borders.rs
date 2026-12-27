//! Automatic annexations use the same influence contest for founding,
//! completed wonders, received envoys and culture.
use crate::modifiers::{self, EvalContext};
use c6_core::{CityId, EntityId, PlayerId, PlotId};
use c6_rules::{Channel, CompiledRules, TargetKind};
use c6_state::{GameState, PlayerKind, WorldMut};

const RANGE: i32 = 5;
const MINOR_START: u32 = 5;

fn candidates(r: &CompiledRules, s: &GameState, city: CityId) -> Vec<PlotId> {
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
    let sources = modifiers::PlotSources::new(r, s, c.owner, None);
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
            } else if b.has_village(p) || b.improvement(p).is_some() {
                cost -= 5
            }
            if b.natural_wonder(p).is_some() {
                cost -= 105
            }
            let output = super::yields::prepared_plot(r, s, p, c.owner, sources.as_ref());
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

fn annex(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, p: PlotId) {
    crate::climate::coast::claim(r, w, city, p);
    crate::world::activate_annexed_plot(r, w, p);
    super::reassign_citizens(r, w, city);
}

pub(crate) fn acquire(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, count: u32) {
    for _ in 0..count {
        let Some(p) = pick(r, w, city) else { break };
        annex(r, w, city, p);
    }
}

pub(crate) fn founding(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let kind = s.players().get(owner).unwrap().kind;
    let target = match kind {
        PlayerKind::Major => {
            6 + u32::from(s.start_era().opening().extra_tiles)
                + modifiers::sum_i32(
                    r,
                    s,
                    TargetKind::Player,
                    Channel::FoundingTiles,
                    &EvalContext::for_player(owner),
                )
                .max(0) as u32
        }
        PlayerKind::CityState => MINOR_START,
        _ => return,
    };
    let missing = target.saturating_sub(c.plots_acquired);
    acquire(r, w, city, missing);
    if kind == PlayerKind::CityState {
        influence(r, w, owner)
    }
}

/// The highest effective delegation determines the entitlement. Territory
/// loss never refunds an acquisition, and competing delegations do not add.
pub(crate) fn influence(r: &CompiledRules, w: &mut WorldMut<'_>, minor: PlayerId) {
    let s = w.state();
    let Some(p) = s
        .players()
        .get(minor)
        .filter(|p| p.kind == PlayerKind::CityState)
    else {
        return;
    };
    let most = s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, _)| s.effective_envoys(id, minor))
        .max()
        .unwrap_or(0);
    if most <= 0 {
        return;
    }
    for city in p.cities.clone() {
        let Some(c) = w.state().cities().get(city) else {
            continue;
        };
        let n = (MINOR_START + most as u32).saturating_sub(c.plots_acquired);
        acquire(r, w, city, n);
    }
}

pub(super) fn activate(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    owner: PlayerId,
    culture: i32,
) {
    let s = w.state();
    if s.congress()
        .outcome(c6_state::congress::Target::Borders(owner))
        == Some(false)
    {
        return;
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
        let cost = super::border_culture_cost_at_speed(c.culture_border_count, s.game_speed());
        let stored = c
            .culture_stored
            .saturating_add(culture.max(0) * (100 + pct) / 100);
        let preview = c
            .next_culture_plot
            .filter(|&p| s.board().owner(p).is_none());
        w.edit_city(city, |c| {
            c.culture_stored = if stored >= cost {
                stored - cost
            } else {
                stored
            }
        });
        if stored >= cost
            && let Some(p) = preview.or_else(|| pick(r, w, city))
        {
            annex(r, w, city, p);
            w.edit_city(city, |c| {
                c.culture_border_count = c.culture_border_count.saturating_add(1)
            });
        }
    }
    // Even civilization levels unable to expand culturally draw a preview.
    let next = pick(r, w, city);
    w.edit_city(city, |c| c.next_culture_plot = next);
}
