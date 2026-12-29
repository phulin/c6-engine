//! XP2 Economic::Manager counts deposits, independently of the inventory
//! available for trade, consumption or amenities.
use super::{CompiledRules, GameState, Player, PlayerKind, PlotId, ResourceClass, extracted};
use crate::progression::ages;
use c6_core::{BitMask64, EntityId, PlayerId};
use c6_state::{MomentKey, WorldMut};

pub(crate) mod opportunities;

#[derive(Default)]
pub(crate) struct Bonus {
    pub gold: i32,
    pub tourism_percent: i32,
}

pub(super) struct Holdings {
    pub controlled: [u32; 64],
    industries: BitMask64,
    corporations: BitMask64,
}

fn deposits(s: &GameState, p: &Player) -> impl Iterator<Item = PlotId> {
    p.cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .flat_map(|city| city.territory.iter().copied())
}

pub(super) fn holdings(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    mode: &c6_rules::IndustryRules,
) -> Holdings {
    holdings_after_removal(r, s, p, mode, None)
}

pub(super) fn holdings_after_removal(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    mode: &c6_rules::IndustryRules,
    removed: Option<PlotId>,
) -> Holdings {
    let mut h = Holdings {
        controlled: [0; 64],
        industries: BitMask64::EMPTY,
        corporations: BitMask64::EMPTY,
    };
    let b = s.board();
    // OnImprovementDestroyed recalculates control before a subsequent
    // build. Losing the last domestic copy also drops the minor's copies.
    for site in deposits(s, p).filter(|&site| Some(site) != removed) {
        let Some(k) = b.resource(site) else { continue };
        if b.owner(site) != Some(p.id) || r.resource(k).class != ResourceClass::Luxury {
            continue;
        }
        // HasIndustryOf includes disabled industries. Pillage removes the
        // extracted copy but leaves the multiplier on remaining deposits.
        if b.improvement(site) == Some(mode.kind) {
            h.industries.insert(k.index());
        } else if b.improvement(site) == Some(mode.corporation) {
            h.corporations.insert(k.index());
        }
        if s.sees_resource(p, r.resource(k)) && extracted(r, s, site, k) {
            h.controlled[k.index()] += 1;
        }
    }
    // A minor contributes visible plots only for resources for which
    // the suzerain already extracts at least one copy of their own.
    for (id, m) in s.players().iter() {
        if m.kind != PlayerKind::CityState || !m.alive || s.suzerain(id) != Some(p.id) {
            continue;
        }
        for site in deposits(s, m) {
            if let Some(k) = b.resource(site)
                && h.controlled[k.index()] > 0
                && s.sees_resource(m, r.resource(k))
            {
                h.controlled[k.index()] += 1;
            }
        }
    }
    h
}

fn totals(s: &GameState) -> [u32; 64] {
    let b = s.board();
    let mut world = [0; 64];
    for i in 0..b.plot_count() {
        if let Some(k) = b.resource(PlotId::from_index(i)) {
            world[k.index()] += 1;
        }
    }
    world
}

fn qualifies(n: u32, total: u32) -> bool {
    // FixedPointT<8> truncates 0.60 before multiplying and rounding up.
    total > 0 && n >= (total * (60 * 256 / 100)).div_ceil(256)
}

pub(crate) fn record(r: &CompiledRules, w: &mut WorldMut<'_>) {
    let Some(mode) = &r.industry else { return };
    let s = w.state();
    let mut world = None;
    let mut awards = Vec::new();
    for (id, p) in s.players().iter() {
        if p.kind != PlayerKind::Major
            || !p.alive
            || s.history().contains(&(id, MomentKey::LuxuryMonopoly))
        {
            continue;
        }
        let h = holdings(r, s, p, mode);
        if let Some(i) =
            h.controlled.iter().enumerate().position(|(i, &n)| {
                n > 0 && qualifies(n, world.get_or_insert_with(|| totals(s))[i])
            })
        {
            awards.push((i, id));
        }
    }
    // Economic::Manager iterates resources first, then living majors.
    awards.sort_unstable();
    for (_, id) in awards {
        ages::record_with_rules(r, w, id, ages::Moment::First(MomentKey::LuxuryMonopoly));
    }
}

pub(crate) fn bonus(r: &CompiledRules, s: &GameState, p: &Player) -> Bonus {
    let mut result = Bonus::default();
    let Some(mode) = &r.industry else {
        return result;
    };
    if p.kind != PlayerKind::Major || !p.alive {
        return result;
    }
    let h = holdings(r, s, p, mode);
    if !h.controlled.iter().any(|&n| n > 0) {
        return result;
    }
    let world = totals(s);
    let mut tourism = Vec::new();
    for (i, &n) in h.controlled.iter().enumerate() {
        if !qualifies(n, world[i]) {
            continue;
        }
        result.gold += match n * 100 / world[i] {
            100.. => 25,
            75.. => 10,
            _ => 5,
        };
        tourism.push((
            i,
            n as i32
                * (1 + 2 * i32::from(h.industries.contains(i))
                    + 2 * i32::from(h.corporations.contains(i))),
        ));
    }
    if result.gold == 0 {
        return result;
    }
    for (id, other) in s.players().iter() {
        if id == p.id || !other.alive || other.kind != PlayerKind::Major {
            continue;
        }
        let rival = holdings(r, s, other, mode);
        for &(i, amount) in &tourism {
            if rival.controlled[i] == 0 {
                result.tourism_percent += amount;
            }
        }
        // Once per outgoing partner, regardless of number of monopolies.
        if outgoing(s, p.id, id) {
            result.gold += 5;
        }
    }
    result
}

fn outgoing(s: &GameState, actor: PlayerId, other: PlayerId) -> bool {
    s.trade_routes().iter().any(|(_, route)| {
        route.owner == actor
            && s.cities()
                .get(route.destination)
                .is_some_and(|c| c.owner == other)
    })
}

fn corporation(
    s: &GameState,
    mode: &c6_rules::IndustryRules,
    k: c6_core::ResourceKind,
    except: Option<PlotId>,
) -> Option<(PlayerId, PlotId)> {
    let b = s.board();
    s.players().iter().find_map(|(id, p)| {
        deposits(s, p)
            .find(|&site| {
                Some(site) != except
                    && b.improvement(site) == Some(mode.corporation)
                    && b.resource(site) == Some(k)
            })
            .map(|site| (id, site))
    })
}

pub(super) fn corporation_site(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    mode: &c6_rules::IndustryRules,
    k: c6_core::ResourceKind,
) -> Result<(), &'static str> {
    let held = holdings(r, s, p, mode).controlled[k.index()];
    // CanHaveCorporation reduces the minimum on scarce maps.
    if held < totals(s)[k.index()].min(3) {
        return Err("insufficient controlled luxury deposits");
    }
    if let Some((owner, _)) = corporation(s, mode, k, None)
        && let Some(rival) = s.players().get(owner)
        && held <= holdings(r, s, rival, mode).controlled[k.index()]
    {
        return Err("must control more copies than the existing Corporation");
    }
    Ok(())
}

pub(in crate::economy) fn takeover(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    mode: &c6_rules::IndustryRules,
    plot: PlotId,
) {
    let s = w.state();
    let Some(k) = s.board().resource(plot) else {
        return;
    };
    if let Some((_, site)) = corporation(s, mode, k, Some(plot)) {
        let city = s.board().city_owner(site);
        w.set_improvement(site, c6_core::ImprovementKind::NONE);
        crate::economy::site_supply_changed(r, w, site);
        if let Some(id) = city {
            crate::economy::reassign_citizens(r, w, id);
        }
    }
}
