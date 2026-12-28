//! XP2 stores one zoning plot and one progress account per district type.
//! Repeatable districts can change plots without abandoning that work.
use super::district_cost;
use c6_core::{CityId, DistrictId, DistrictKind};
use c6_rules::{CompiledRules, DistrictRole};
use c6_state::{City, District, GameState, ProductionItem, ProductionOrder, WorldMut};

// City placement bypasses PreCreateDistrict. A new city center has a
// zero stored price until its first repair order locks the player price.
pub(super) fn tracked(r: &CompiledRules, k: DistrictKind) -> bool {
    let def = r.district(k);
    def.repeatable || def.role == DistrictRole::Center
}

pub(super) fn kind(s: &GameState, item: ProductionItem) -> Option<DistrictKind> {
    match item {
        ProductionItem::District { kind, .. } => Some(kind),
        ProductionItem::RepairDistrict(id) => Some(s.districts().get(id)?.kind),
        _ => None,
    }
}

fn zoned<'a>(s: &'a GameState, c: &City, k: DistrictKind) -> Option<&'a District> {
    c.zoning
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| d.kind == k)
}
fn pillaged<'a>(s: &'a GameState, c: &City, k: DistrictKind) -> Option<&'a District> {
    c.districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| d.kind == k && d.pillaged)
}

pub(super) fn matches_site(item: ProductionItem, d: &District) -> bool {
    item == ProductionItem::RepairDistrict(d.id)
        || item
            == (ProductionItem::District {
                kind: d.kind,
                plot: d.plot,
            })
}

// Queued repairs expose only the work beyond the free 75%. A site with
// existing zoning can have less than that invested when it is pillaged.
fn absolute(order: ProductionOrder, whole: i32) -> (i32, u8) {
    let base = if matches!(order.item, ProductionItem::RepairDistrict(_)) {
        (whole * 100 - order.cost).max(0)
    } else {
        0
    };
    (order.progress.saturating_add(base), order.fraction)
}

/// Current district progress in Q8, before overflow. Ordinary sites keep
/// only paid production in a repair order. Repeatable sites share one
/// absolute account, even if construction switches to a different plot.
pub fn district_progress_q8(r: &CompiledRules, s: &GameState, c: &City, k: DistrictKind) -> i64 {
    let (paid, fraction) = if tracked(r, k) {
        let Some(d) = zoned(s, c, k).or_else(|| pillaged(s, c, k)) else {
            return 0;
        };
        let order = quote(
            s,
            c,
            k,
            ProductionItem::District {
                kind: k,
                plot: d.plot,
            },
            d.construction_cost,
        );
        (order.progress, order.fraction)
    } else {
        let Some(d) = c
            .districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .find(|d| d.kind == k)
        else {
            return 0;
        };
        let free = if d.pillaged {
            d.construction_cost * 100 - district_cost::repair(d.construction_cost)
        } else {
            0
        };
        let (invested, fraction) = c
            .queue
            .iter()
            .find(|o| matches_site(o.item, d) && o.has_progress())
            .map_or((d.suspended_progress, d.suspended_fraction), |o| {
                (o.progress, o.fraction)
            });
        (invested.saturating_add(free), fraction)
    };
    (i64::from(paid) * super::settlement::CENT + i64::from(fraction)) / super::settlement::TICK
}

pub(super) fn quote(
    s: &GameState,
    c: &City,
    k: DistrictKind,
    item: ProductionItem,
    whole: i32,
) -> ProductionOrder {
    let baseline = whole * 100 - district_cost::repair(whole);
    let (progress, fraction) = if let Some(d) = zoned(s, c, k) {
        c.queue
            .iter()
            .find(|o| matches_site(o.item, d))
            .map_or((d.suspended_progress, d.suspended_fraction), |o| {
                absolute(*o, whole)
            })
    } else if pillaged(s, c, k).is_some_and(|d| d.construction_cost > 0) {
        (baseline, 0)
    } else {
        (0, 0)
    };
    let free = if matches!(item, ProductionItem::RepairDistrict(_)) && progress >= baseline {
        baseline
    } else {
        0
    };
    ProductionOrder {
        item,
        progress: progress - free,
        fraction,
        cost: whole * 100 - free,
    }
}

// GetTurnsLeft uses the stored zoning plot for site bonuses, and only
// falls back to the requested plot for a river crossing before placement.
// An ordinary district keeps its progress at the site when suspended.
pub(super) fn forecast_site(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    item: ProductionItem,
) -> ProductionItem {
    let ProductionItem::District { kind, .. } = item else {
        return item;
    };
    let site = if tracked(r, kind) {
        zoned(s, c, kind)
    } else {
        c.districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .find(|d| d.kind == kind && !d.completed)
    };
    site.map_or(item, |d| ProductionItem::District { kind, plot: d.plot })
}

pub(super) fn forecast(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    item: ProductionItem,
) -> Option<(i32, u8)> {
    let k = kind(s, item)?;
    if !tracked(r, k) {
        return None;
    }
    let first = c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| d.kind == k)?;
    let order = quote(
        s,
        c,
        k,
        item,
        district_cost::price(r, s, c.owner, k, first.plot),
    );
    Some((order.progress, order.fraction))
}

pub(super) fn pause(w: &mut WorldMut<'_>, id: DistrictId, order: ProductionOrder) {
    let d = w.state().districts().get(id).unwrap();
    let (progress, fraction) = absolute(order, d.construction_cost);
    w.edit_district(id, |d| {
        d.suspended_progress = progress;
        d.suspended_fraction = fraction;
    });
}

pub(super) fn clear(w: &mut WorldMut<'_>, city: CityId, k: DistrictKind) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let Some(old) = zoned(s, c, k) else { return };
    let id = old.id;
    let queued = c.queue.iter().position(|o| matches_site(o.item, old));
    if old.suspended_progress != 0 || old.suspended_fraction != 0 {
        w.edit_district(id, |d| {
            d.suspended_progress = 0;
            d.suspended_fraction = 0;
        });
    }
    w.edit_city(city, |c| {
        c.zoning.retain(|&i| i != id);
        if let Some(i) = queued {
            c.queue[i].progress = 0;
            c.queue[i].fraction = 0;
        }
    });
}

// PreCreateCanalConnection overwrites the wonder builder's zoning plot,
// even across city borders. Its production stays in the same type account.
pub(super) fn connect(w: &mut WorldMut<'_>, city: CityId, id: DistrictId) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let d = s.districts().get(id).unwrap();
    let k = d.kind;
    let order = quote(
        s,
        c,
        k,
        ProductionItem::District {
            kind: k,
            plot: d.plot,
        },
        d.construction_cost,
    );
    clear(w, city, k);
    pause(w, id, order);
    w.edit_city(city, |c| c.zoning.push(id));
}

pub(super) fn activate(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, id: DistrictId) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let d = s.districts().get(id).unwrap();
    let k = d.kind;
    let whole = district_cost::price(r, s, c.owner, k, d.plot);
    let order = quote(s, c, k, c.queue[0].item, whole);
    if d.construction_cost != whole {
        w.edit_district(id, |d| d.construction_cost = whole);
    }
    clear(w, city, k);
    w.edit_city(city, |c| {
        c.zoning.push(id);
        c.queue[0] = order;
    });
}

// CheckIfDistrictFinished repairs the first pillaged instance before
// completing any new site. Only repairing the zoned plot clears progress.
pub(super) fn completion(
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
    cost: i32,
    progress: i32,
    fraction: u8,
) -> ProductionItem {
    let s = w.state();
    let Some(k) = kind(s, item) else { return item };
    let c = s.cities().get(city).unwrap();
    let Some(target) = pillaged(s, c, k) else {
        return item;
    };
    let repair = ProductionItem::RepairDistrict(target.id);
    if let Some(d) = zoned(s, c, k)
        && target.id != d.id
    {
        pause(
            w,
            d.id,
            ProductionOrder {
                item,
                cost,
                progress,
                fraction,
            },
        );
    }
    repair
}

// Public CanZone uses the first pillaged district for environmental
// restrictions, but Districts::IsOccupiedByEnemy(type) checks the first
// instance. The actual requested plot still passes placement validation.
pub(super) fn check_existing(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    k: DistrictKind,
) -> Result<(), &'static str> {
    let Some(first) = c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| d.kind == k)
    else {
        return Ok(());
    };
    let existing = if r.district(k).repeatable {
        pillaged(s, c, k).unwrap_or(first)
    } else {
        first
    };
    if s.board().is_flooded(existing.plot) || s.fallout(existing.plot) > 0 {
        return Err("existing district flooded or contaminated");
    }
    if super::wonder_sites::occupied(r, s, c.owner, first.plot) {
        return Err("district occupied by enemy");
    }
    // Public CanZone tests the selected instance by location, even
    // when it was started independently of the wonder.
    if s.board().wonder_sites().iter().any(|site| {
        r.wonder(site.kind).canal && s.board().geometry().is_adjacent(site.plot, existing.plot)
    }) {
        return Err("canal extension under construction");
    }
    Ok(())
}
