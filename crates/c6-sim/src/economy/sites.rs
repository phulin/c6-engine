//! Production sites. Evaluate city-wide rules once before testing plots
//! in district territory order or the wonder’s clockwise city rings.
use super::{CITY_WORK_RADIUS, construction::OrderCheck};
use crate::modifiers::Evaluation;
use crate::state::{City, GameState, Player, ProductionItem};
use c6_core::{BitMask64, DistrictKind, PlotId, WonderKind};
use c6_rules::{Channel, CompiledRules, TargetKind};

/// Position zero is the center. District selection still uses territory order.
#[derive(Clone)]
pub(crate) struct Sites {
    plots: Vec<PlotId>,
    wonders: Vec<Mask>,
    districts: Vec<Mask>,
    improvements: Vec<Mask>,
}

// Preserve command rejection reasons without running the validators on a miss.
#[derive(Clone, Default)]
struct Mask {
    valid: BitMask64,
    errors: Vec<(&'static str, BitMask64)>,
}
impl Mask {
    fn record(&mut self, i: usize, result: Result<(), &'static str>) {
        self.valid.remove(i);
        for (_, bits) in &mut self.errors {
            bits.remove(i);
        }
        match result {
            Ok(()) => {
                self.valid.insert(i);
            }
            Err(reason) => {
                if let Some((_, bits)) = self.errors.iter_mut().find(|(e, _)| *e == reason) {
                    bits.insert(i);
                } else {
                    self.errors.push((reason, BitMask64::bit(i)));
                }
            }
        }
    }
}
impl Sites {
    pub(crate) fn new(r: &CompiledRules, s: &GameState, c: &City) -> Self {
        Self {
            plots: s.board().geometry().city_plots(c.plot).collect(),
            wonders: vec![Mask::default(); r.wonders.len()],
            districts: vec![Mask::default(); r.districts.len() * 2],
            improvements: vec![Mask::default(); r.improvements.len() * 4],
        }
    }

    pub(crate) fn update(&mut self, s: &GameState, c: &City, full: bool, changed: &[PlotId]) {
        use super::actions::BuilderAction::*;
        let r = s.content.compiled();
        let Some(player) = s.players().get(c.owner) else {
            return;
        };
        let g = s.board().geometry();
        for (i, &p) in self.plots.iter().enumerate() {
            if s.board().city_owner(p) != Some(c.id) {
                continue;
            }
            let local = full || changed.iter().any(|&q| g.distance(p, q) <= 2);
            if local {
                for def in &r.wonders {
                    self.wonders[def.kind.index()]
                        .record(i, super::wonder_sites::lasting(r, s, c, player, def, p));
                }
                for def in r.available_districts() {
                    let j = def.kind.index() * 2;
                    self.districts[j].record(
                        i,
                        super::placement::lasting::<false>(r, s, c, player, def, p),
                    );
                    self.districts[j + 1].record(
                        i,
                        super::placement::lasting::<true>(r, s, c, player, def, p),
                    );
                }
            }
            for def in r.available_improvements() {
                let k = def.kind;
                if (!local && !def.one_per_city)
                    || def.requires_adjacent_bonus_or_luxury
                    || def.adjacent_sea_resource
                    || r.industry.as_ref().is_some_and(|ind| ind.enterprise(k))
                {
                    continue;
                }
                for (clear, action) in [
                    None,
                    Some(RemoveFeature),
                    Some(HarvestResource),
                    Some(RemoveImprovement),
                ]
                .into_iter()
                .enumerate()
                {
                    let result =
                        super::construction::improvements::lasting(r, s, c.owner, p, k, action);
                    self.improvements[4 * k.index() + clear].record(i, result.map(|_| ()));
                }
            }
        }
    }
}
pub(super) enum Site {
    Wonder(WonderKind),
    District(DistrictKind, bool),
    Improvement(c6_core::ImprovementKind, usize),
}
pub(super) fn allowed(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    plot: PlotId,
    site: Site,
    check: impl FnOnce() -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if !std::ptr::eq(r, s.content.compiled())
        || !s
            .cities()
            .get(c.id)
            .is_some_and(|city| std::ptr::eq(c, city))
        || s.board().city_owner(plot) != Some(c.id)
    {
        return check();
    }
    let masks = s.derived().sites[c.id.index()]
        .as_ref()
        .expect("settled sites");
    let Some(index) = masks.plots.iter().position(|&p| p == plot) else {
        return check();
    };
    let slot = match site {
        Site::Wonder(k) => &masks.wonders[k.index()],
        Site::District(k, forecast) => &masks.districts[2 * k.index() + usize::from(forecast)],
        Site::Improvement(k, clear) => &masks.improvements[4 * k.index() + clear],
    };
    if slot.valid.contains(index) {
        Ok(())
    } else {
        Err(slot
            .errors
            .iter()
            .find(|(_, bits)| bits.contains(index))
            .expect("site rejection")
            .0)
    }
}

type SiteResult = Result<PlotId, &'static str>;

fn select(
    city: &City,
    requested: Option<PlotId>,
    check: impl Fn(PlotId) -> Result<(), &'static str>,
) -> SiteResult {
    if let Some(plot) = requested {
        check(plot)?;
        return Ok(plot);
    }
    city.territory
        .iter()
        .copied()
        .find(|&plot| check(plot).is_ok())
        .ok_or("no valid site")
}

pub(super) fn unlocked(
    rules: &CompiledRules,
    player: &Player,
    kind: DistrictKind,
) -> Result<(), &'static str> {
    let leader = rules.leader(player.leader);
    let def = rules.district(kind);
    if leader.is_some_and(|l| l.district(kind) != kind) {
        return Err("replaced by civilization unique");
    }
    if def.unique && !player.unique_districts.contains(kind.index()) {
        return Err("unique district unavailable");
    }
    if def.role == c6_rules::DistrictRole::Center {
        return Err("cannot construct city center");
    }
    if let Some(t) = def.prereq_tech
        && !player.has_tech(t)
        && !leader
            .and_then(|l| l.district_tech_unlock)
            .is_some_and(|(district, tech)| district == kind && player.has_tech(tech))
    {
        return Err("missing prerequisite technology");
    }
    if let Some(c) = def.prereq_civic
        && !player.has_civic(c)
    {
        return Err("missing prerequisite civic");
    }

    Ok(())
}

/// Includes unfinished reservations. A district already under construction
/// may still be resumed even if the player has reached the limit.
pub fn district_limit_allows(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    kind: DistrictKind,
) -> bool {
    !matches!(
        rules.district(kind).role,
        c6_rules::DistrictRole::Government | c6_rules::DistrictRole::DiplomaticQuarter
    ) || !player
        .cities
        .iter()
        .filter_map(|&c| state.cities().get(c))
        .flat_map(|c| &c.districts)
        .any(|&id| state.districts().get(id).is_some_and(|d| d.kind == kind))
}

/// Population-limited zoning. A placed district reserves a slot even
/// while unfinished, suspended or pillaged. An unplaced queue entry does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DistrictCapacity {
    pub used: usize,
    pub limit: usize,
}
impl DistrictCapacity {
    pub fn available(self) -> usize {
        self.limit.saturating_sub(self.used)
    }
}

pub fn district_capacity(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
) -> DistrictCapacity {
    let extra = Evaluation::for_city(rules, state, city.owner, city.id)
        .sum_i32(TargetKind::City, Channel::DistrictCapacity);
    let cap = usize::from(city.population).div_ceil(3)
        + extra.max(0) as usize
        + usize::from(city.engineers.districts);
    let existing = city
        .districts
        .iter()
        .filter(|&&did| {
            state
                .districts()
                .get(did)
                .is_some_and(|d| rules.district(d.kind).specialty)
        })
        .count();
    DistrictCapacity {
        used: existing,
        limit: cap,
    }
}

pub(super) fn district(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    kind: DistrictKind,
    requested: Option<PlotId>,
    check: OrderCheck,
) -> SiteResult {
    let city_id = city.id;
    let def = rules.district(kind);
    if requested.is_some_and(|p| state.in_park(p)) {
        return Err("protected national park");
    }
    unlocked(rules, player, kind)?;
    if check == OrderCheck::New {
        super::zoning::check_existing(rules, state, city, kind)?;
    }
    for d in city
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
    {
        if def.exclusive_with == Some(d.kind) || rules.district(d.kind).exclusive_with == Some(kind)
        {
            return Err("mutually exclusive district");
        }
        if d.kind != kind {
            continue;
        }
        if d.completed {
            if !def.repeatable {
                return Err("district already exists in city");
            }
            continue;
        }
        if !d.pillaged
            && !state.board().is_flooded(d.plot)
            && d.city == city_id
            && state.board().district(d.plot) == Some(d.id)
            && requested.is_none_or(|p| p == d.plot)
            && state.board().city_owner(d.plot) == Some(city_id)
            && state.board().owner(d.plot) == Some(player.id)
            && city.territory.contains(&d.plot)
            && !state.in_park(d.plot)
            && super::placement::can_resume(rules, state, d, player.id)
        {
            return Ok(d.plot);
        }
        if !def.repeatable {
            return Err("district already under construction");
        }
    }
    if !district_limit_allows(rules, state, player, kind) {
        return Err("one district of this kind per empire");
    }
    if def.specialty {
        let capacity = district_capacity(rules, state, city);
        // Internal CanZone has an additional population fallback for
        // queued items when district capacity has fallen since submission.
        if capacity.available() == 0
            && (check != OrderCheck::Front
                || usize::from(city.population) < 3 * (capacity.used + 1))
        {
            return Err("city at specialty district capacity");
        }
    }

    select(city, requested, |plot| {
        if requested.is_none() && state.in_park(plot) {
            return Err("protected national park");
        }
        if (requested.is_some() && !city.territory.contains(&plot))
            || state.board().geometry().distance(city.plot, plot) > CITY_WORK_RADIUS
        {
            return Err("plot outside city workable range");
        }
        if plot == city.plot || state.board().has_structure(plot) {
            return Err("plot already occupied");
        }
        if state.board().natural_wonder(plot).is_some() {
            return Err("natural wonder tile");
        }
        super::placement::valid(rules, state, city, player, def, plot)
    })
}

pub(super) fn wonder_check<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
    player: &'a Player,
    kind: WonderKind,
    check: OrderCheck,
) -> Result<impl Fn(PlotId) -> Result<(), &'static str> + 'a, &'static str> {
    let leader = rules.leader(player.leader);
    let has_building = |b| {
        city.has_operating_building(b)
            || leader.is_some_and(|l| city.has_operating_building(l.building(b)))
    };
    if city.owner != player.id {
        return Err("wrong wonder owner");
    }
    let def = rules.wonders.get(kind.index()).ok_or("unknown wonder")?;
    if def
        .obsolete_start
        .is_some_and(|era| state.start_era() >= era)
    {
        return Err("wonder obsolete at configured start");
    }
    let repair = state.wonder_city(kind) == Some(city.id) && state.board().wonder_pillaged(kind);
    if !repair && state.wonder_ever_built(kind) {
        return Err("wonder already built");
    }
    if let Some(t) = def.prereq_tech
        && !player.has_tech(t)
    {
        return Err("missing prerequisite technology");
    }
    if let Some(c) = def.prereq_civic
        && !player.has_civic(c)
    {
        return Err("missing prerequisite civic");
    }

    // HasBeenPlaced and HasProductionProgress are separate XP2 tests.
    // A reservation survives a queue edit even before the first investment.
    let placed = (!repair)
        .then(|| super::wonder_construction::started(state, player, kind))
        .flatten();
    if placed.is_some_and(|site| site.city != city.id) {
        return Err("wonder already placed elsewhere");
    }
    let invested = placed.is_some_and(|site| {
        let item = ProductionItem::Wonder {
            kind,
            plot: site.plot,
        };
        city.queue
            .iter()
            .chain(&city.suspended)
            .any(|o| o.item == item && o.has_progress())
    });
    // CanConstruct handles an owned building before the instance cap
    // and construction-site checks. The locationless repair command
    // resolves GetBestWonderLocation to the existing wonder marker.
    if repair || !invested {
        if !repair && def.requires_religion && player.religion.is_none() {
            return Err("must have founded a religion");
        }
        if !def.requires.is_empty() && !def.requires.iter().copied().any(has_building) {
            return Err("missing prerequisite building");
        }
        if let Some(required) = def.adjacent_district {
            super::wonder_sites::district_ready(rules, state, city, player, required)?;
        }
    } else if let Some(site) = placed {
        if state.board().is_flooded(site.plot)
            || state.fallout(site.plot) > 0
            || super::wonder_sites::occupied(rules, state, player.id, site.plot)
        {
            return Err("wonder construction blocked");
        }
        if def.requires.iter().any(|&k| {
            city.pillaged_buildings
                .contains(leader.map_or(k, |l| l.building(k)).index())
        }) {
            return Err("prerequisite building pillaged");
        }
    }
    Ok(move |plot: PlotId| {
        if repair {
            let b = state.board();
            return (plot.index() < b.plot_count()
                && b.wonder(plot) == Some(kind)
                && b.city_owner(plot) == Some(city.id)
                && !b.is_flooded(plot))
            .then_some(())
            .ok_or("invalid wonder repair site");
        }
        if state.in_park(plot) {
            return Err("protected national park");
        }
        if let Some(reserved) = placed {
            if plot != reserved.plot {
                return Err("wonder already placed elsewhere");
            }
            // AddProgress checks city requirements only. OnNewFrontBuilding
            // rechecks the actual plot too, even with work already invested.
            if check == OrderCheck::Continuing
                || (check == OrderCheck::New
                    && city
                        .active_order()
                        .is_some_and(|o| o.item == ProductionItem::Wonder { kind, plot }))
            {
                return Ok(());
            }
        }
        super::wonder_sites::valid(rules, state, city, player, def, plot)
    })
}

pub(super) fn wonder(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    kind: WonderKind,
    plot: PlotId,
    check: OrderCheck,
) -> Result<(), &'static str> {
    wonder_check(rules, state, city, player, kind, check)?(plot)
}

/// The XP2 placement list starts northeast and follows each ring clockwise.
/// A suspended order has only its already reserved construction plot.
pub fn wonder_plots<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
    player: &'a Player,
    kind: WonderKind,
) -> impl Iterator<Item = PlotId> + 'a {
    wonder_check(rules, state, city, player, kind, OrderCheck::New)
        .into_iter()
        .flat_map(move |check| {
            state
                .board()
                .geometry()
                .city_plots(city.plot)
                .filter(move |&p| p != city.plot && check(p).is_ok())
        })
}

/// First legal site per district, preserving territory and catalog order.
pub fn district_sites<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
    player: &'a Player,
) -> impl Iterator<Item = ProductionItem> + 'a {
    rules
        .available_districts()
        .filter(|d| d.role != c6_rules::DistrictRole::Center)
        .filter_map(move |d| {
            let kind = d.kind;
            let plot = district(rules, state, city, player, kind, None, OrderCheck::New).ok()?;
            Some(ProductionItem::District { kind, plot })
        })
}

pub fn wonder_sites<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
    player: &'a Player,
) -> impl Iterator<Item = ProductionItem> + 'a {
    rules.wonders.iter().filter_map(move |w| {
        let kind = w.kind;
        let plot = wonder_plots(rules, state, city, player, kind).next()?;
        Some(ProductionItem::Wonder { kind, plot })
    })
}
