//! Recurring yields, housing, amenities, district adjacency and citizen assignment.

use crate::modifiers::Evaluation;
use crate::state::GameState;
use c6_core::EntityId;
use c6_core::{CityId, PlayerId, PlotId, Yields};
use c6_rules::{Channel, TargetKind};

pub(super) mod buildings;
mod districts;
pub(crate) use districts::adjacency_tourism;
pub use districts::district_output;
mod income;
pub use buildings::{building_output, building_output_before_happiness};
pub use income::{IncomeQ8, research_turns};
use income::{rate, ticks};

pub const CITY_WORK_RADIUS: u32 = 3;

#[derive(Default, Clone, PartialEq)]
pub(crate) struct TileDerived {
    pub(crate) adjacent_terrain: u8,
    pub(crate) tourism_site: bool,
    pub(crate) renewable: bool,
    pub(crate) housing: i32,
    pub(crate) appeal: i32,
    pub(super) adjacency: Yields,
    jobs: super::citizens::Jobs,
    natural: Yields,
}

fn unworkable(s: &GameState, p: PlotId) -> bool {
    let b = s.board();
    b.wonder(p).is_some()
        || b.wonder_site(p).is_some()
        || b.blocked_feature(p)
        || (b.terrain(p) == c6_rules::Terrain::Mountain
            && b.owner(p).and_then(|id| s.players().get(id)?.leader)
                != Some(c6_rules::Leader::Pachacuti))
}

impl TileDerived {
    pub(crate) fn jobs(&self) -> Option<super::citizens::Jobs> {
        (self.jobs.capacity > 0).then_some(self.jobs)
    }

    pub(crate) fn worker_yields(&self) -> Yields {
        self.jobs.yields
    }

    pub(crate) fn build(s: &GameState, p: PlotId) -> Self {
        let b = s.board();
        let (mut jobs, natural) = tile(s, p, b.owner(p));
        // A plot may produce yields even when it offers no worker slot.
        let y = jobs.yields;
        let improvement = b.improvement(p).map(|k| s.rules().improvement(k));
        if improvement.is_some_and(|def| def.unworkable)
            || [y.food, y.production, y.gold, y.science, y.culture, y.faith]
                .into_iter()
                .all(|v| v <= 0)
        {
            jobs.capacity = 0;
        }
        let adjacency = b
            .district(p)
            .and_then(|id| s.districts().get(id))
            .map_or(Yields::ZERO, |d| {
                super::adjacency::at_event(s, d.kind, p, None)
            });
        Self {
            adjacent_terrain: s.tile(p).adjacent_terrain,
            renewable: improvement.is_some_and(|d| d.renewable_power > 0),
            housing: improvement
                .filter(|_| !b.is_improvement_pillaged(p))
                .map_or(0, |d| improvement_housing(s, p, d)),
            tourism_site: improvement.is_some_and(|d| {
                d.appeal_tourism
                    || d.unconditional_culture_tourism
                    || d.food_tourism_tech.is_some()
                    || d.culture_tourism_tech.is_some()
                    || d.faith_tourism_tech.is_some()
            }),
            appeal: s.tile(p).appeal,
            jobs,
            adjacency,
            natural,
        }
    }
}

/// Plot output in hundredths. The observer supplies technology on neutral land.
pub fn plot_yields(state: &GameState, plot: PlotId, observer: Option<PlayerId>) -> Yields {
    if state.board().owner(plot).is_some() {
        return state.tile(plot).jobs.yields;
    }
    tile(state, plot, observer).0.yields
}

/// XP2 compares the full plot with its natural output. Plot modifiers
/// supplied by buildings and policies count even when the tile is unworked.
pub(crate) fn developed_yields(s: &GameState, p: PlotId, actor: PlayerId) -> Yields {
    if s.board().owner(p).is_some() {
        let t = s.tile(p);
        return t.jobs.yields - t.natural;
    }
    let (jobs, natural) = tile(s, p, Some(actor));
    jobs.yields - natural
}

// Natural and developed output share terrain, resource visibility and
// natural wonder adjacency. Apply the center minimum only to developed
// output, before adding either kind of adjacency.
fn tile(
    state: &GameState,
    plot: PlotId,
    observer: Option<PlayerId>,
) -> (super::citizens::Jobs, Yields) {
    let revealed = state.board().resource(plot).is_some_and(|k| {
        let res = state.rules().resource(k);
        (res.reveal_tech.is_none() && res.reveal_civic.is_none())
            || state
                .board()
                .owner(plot)
                .or(observer)
                .and_then(|o| state.players().get(o))
                .is_some_and(|p| state.sees_resource(p, res))
    });
    tile_output(state, plot, revealed)
}

// The preview alone needs both possible scores. Include the resource
// before drought and truncate each channel independently.
pub(super) fn border_scores(s: &GameState, p: PlotId) -> [i32; 2] {
    let score = |visible| {
        let y = tile_output(s, p, visible).0.yields;
        [y.food, y.production, y.gold, y.science, y.culture, y.faith]
            .into_iter()
            .map(|v| v / 100)
            .sum()
    };
    let plain = score(false);
    [
        plain,
        if s.board().resource(p).is_some() {
            score(true)
        } else {
            plain
        },
    ]
}

fn tile_output(state: &GameState, plot: PlotId, revealed: bool) -> (super::citizens::Jobs, Yields) {
    let rules = state.rules();
    // XP2 GetYield retains terrain and resource output under fallout.
    // Citizen assignment checks IsAllowedToWorkFallout, which permits a
    // valid owner. Pillaged improvements lose their own output below.
    let b = state.board();
    // Rules::Yields takes resource visibility and improvement upgrades
    // from the actual owner whenever the plot has one.
    let owner = b.owner(plot);
    // Rules::Yields checks the wonder marker before terrain, resources
    // or specialists, including an unfinished site or damaged building.
    // Impassable terrain and features also return zero before adjacency.
    // This applies even to unowned plots scored for border expansion.
    if unworkable(state, plot) {
        return Default::default();
    }
    if let Some(jobs) = super::citizens::specialists(state, plot) {
        return (jobs, Yields::ZERO);
    }
    let mut y = b.terrain(plot).base_yields();
    // Only Inca mountains pass the workability check.
    if b.terrain(plot) == c6_rules::Terrain::Mountain
        && state.world_era() >= c6_rules::Era::Industrial
    {
        y.production += 100;
    }
    if b.is_hills(plot) {
        y.production += 100;
    }
    // Natural features replace terrain yields. Adjacent terrain doubling
    // applies once even when both tiles of one wonder are neighbors.
    let terrain_yields = y;
    let mut doubled = false;
    let mut adjacent = Yields::ZERO;
    let mut natural_adjacent = Yields::ZERO;
    if let Some(site) = b.landmark(plot) {
        y = site.yields;
        if let Some((era, bonus)) = site.era_yields
            && state.world_era() >= era
        {
            y += bonus;
        }
    } else {
        y += b.feature(plot).yields_on(b.terrain(plot));
    }
    let mut appeal = None;
    let unimproved = b.improvement(plot).is_none() && !b.has_camp(plot) && !b.has_goody(plot);
    let disasters = &state.climate().disasters;
    y += disasters.fertility(plot);
    // Great Bath counts all historical floods of the plot's river, including
    // events before construction and floods mitigated by a Dam.
    // GetRiverInstanceForFloodplain uses the first registered
    // river at a confluence, independent of the current feature.
    let bath = if let Some(floodplain) = b.floodplain_rivers(plot).iter().min_by_key(|f| f.river)
        && let Some(river) = disasters.river(floodplain.river)
        && let Some(city) = b.city_owner(plot)
        && rules
            .wonders
            .iter()
            .any(|w| w.prevents_floods && state.operating_wonder_city(w.kind) == Some(city))
    {
        100 * river.floods.iter().sum::<u32>() as i32
    } else {
        0
    };
    for n in b
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if let Some(w) = b
            .natural_wonder(n)
            .and_then(|k| rules.natural_wonders.get(k.index()))
        {
            if !doubled && w.site.double_terrain && b.natural_wonder(plot).is_none() {
                y += terrain_yields;
                doubled = true;
            }
            natural_adjacent += w.adjacent;
            adjacent += w.adjacent;
        }
        // The terrain modifier reads the adjacent improvement type even when pillaged.
        if b.terrain(plot) == c6_rules::Terrain::Mountain
            && b.improvement(n) == Some(c6_core::ImprovementKind::TerraceFarm)
            && b.owner(n) == b.owner(plot)
        {
            adjacent.food += 100;
        }
        if let Some(k) = b.improvement(n)
            && let Some((food, production)) = rules.improvement(k).nazca_unlocks
            && !b.is_improvement_pillaged(n)
            && b.owner(n) == b.owner(plot)
            && let Some(p) = b.owner(plot).and_then(|id| state.players().get(id))
        {
            // Each intact line modifies adjacent plots of its owner, across city borders.
            adjacent.faith += 100;
            if b.resource(plot)
                .is_some_and(|k| state.sees_resource(p, rules.resource(k)))
            {
                adjacent.faith += 100;
            }
            if b.terrain(plot) == c6_rules::Terrain::Desert && p.has_civic(food) {
                adjacent.food += 100;
            }
            if !b.is_hills(plot) && p.has_tech(production) {
                adjacent.production += 100;
            }
        }
        // XP2 evaluates each adjacent district independently. The receiving
        // tile can belong to a different city of the same player. Only
        // pillaging the source building itself suppresses this bonus.
        if unimproved && let Some(d) = b.district(n).and_then(|id| state.districts().get(id)) {
            let rows = &rules.district(d.kind).adjacent_appeal_yields;
            if !rows.is_empty()
                && let Some(source) = state.cities().get(d.city)
                && Some(source.owner) == b.owner(plot)
            {
                for row in rows {
                    if source.has_operating_building(row.building)
                        && source.building_plot(row.building) == Some(n)
                    {
                        let value = *appeal
                            .get_or_insert_with(|| crate::progression::parks::appeal(state, plot));
                        if (row.minimum..=row.maximum).contains(&value) {
                            adjacent += row.yields;
                        }
                    }
                }
            }
        }
    }

    if revealed && let Some(k) = b.resource(plot) {
        y += rules.resource(k).yields;
    }

    let mut natural = y + natural_adjacent;
    y.faith += bath;
    if b.owner(plot).is_some()
        && let Some(imp) = b.improvement(plot)
        && !b.is_improvement_pillaged(plot)
    {
        let def = rules.improvement(imp);
        y += improvement_yields(state, plot, owner, def);
        if def.science_from_appeal_percent != 0 {
            let value = crate::progression::parks::appeal(state, plot);
            y.science += 100 * (value * def.science_from_appeal_percent / 100);
        }
        if let Some((promotion, bonus)) = def.governor
            && let Some(city) = b.city_owner(plot)
            && b.owner(plot)
                .and_then(|id| state.players().get(id))
                .is_some_and(|p| p.has_established_promotion(city, promotion))
        {
            y += bonus;
        }
        if def.renewable_power > 0
            && let Some(city) = b.city_owner(plot)
            && owner.and_then(|o| state.players().get(o)).is_some_and(|p| {
                p.has_established_promotion(city, c6_rules::GovernorPromotion::RenewableEnergy)
            })
        {
            y.gold += 200;
        }
        if def.seaside_resort {
            y.gold += 100 * crate::progression::parks::appeal(state, plot);
        }
    }
    // XP2 raises the developed terrain, feature and resource yields to the
    // center minimum before adjacent features, plot effects and drought.
    if state.city_at_plot(plot).is_some() {
        y = center_minimum(y);
    }
    y += adjacent;
    if crate::progression::parks::forestry(state, plot) {
        y.gold += 200;
    }
    // CityPlots creates the plot yield effect on acquisition. A prospective
    // owner cannot apply their plot modifiers to a border candidate.
    if let Some(player) = b.owner(plot) {
        let mut ctx = Evaluation::for_player(state, player);
        ctx.plot = Some(plot);
        y += ctx.sum_yields(TargetKind::Plot, Channel::YieldFlat);
    }
    if crate::disasters::drought_penalty(state, plot) {
        y.food = (y.food - 100).max(0);
        natural.food = (natural.food - 100).max(0);
    }
    (
        super::citizens::Jobs {
            capacity: 1,
            yields: y,
        },
        natural,
    )
}

/// City center plot yields: terrain+feature raised to minimum 2 Food / 1 Production.
pub fn city_center_yields(state: &GameState, plot: PlotId, owner: PlayerId) -> Yields {
    plot_yields(state, plot, Some(owner))
}
fn center_minimum(mut y: Yields) -> Yields {
    if y.food < 200 {
        y.food = 200;
    }
    if y.production < 100 {
        y.production = 100;
    }
    y
}

// Base half housing pools inside the working rings. Whole-point
// improvement modifiers also apply beyond them.
fn improvement_housing(s: &GameState, plot: PlotId, d: &c6_rules::ImprovementDef) -> i32 {
    let Some(city) = s.board().city_owner(plot).and_then(|id| s.cities().get(id)) else {
        return 0;
    };
    let mut value = 0;
    if d.housing_hundredths != 0
        && s.board().geometry().distance(city.plot, plot) <= CITY_WORK_RADIUS
    {
        value = d.housing_hundredths;
    }
    if let Some(p) = s.players().get(city.owner) {
        if let Some((kind, amount)) = s
            .rules()
            .leader(p.leader)
            .and_then(|l| l.improvement_housing)
            && kind == d.kind
        {
            value += 100 * amount;
        }
        if d.housing_civic.is_some_and(|k| p.has_civic(k)) {
            value += 100;
        }
        if d.housing_tech.is_some_and(|k| p.has_tech(k)) {
            value += 100;
        }
    }
    value
}

/// Housing total for `city_id` (in whole housing, floored from hundredths).
pub fn city_housing(state: &GameState, city_id: CityId) -> i32 {
    let rules = state.rules();
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let b = state.board();
    // Water housing: Fresh Water 5, Coast 3, None 2.
    let leader = state
        .players()
        .get(city.owner)
        .and_then(|p| rules.leader(p.leader));
    let water = if leader.is_some_and(|l| l.ignores_water_housing) {
        200
    } else if b.has_fresh_water(city.plot)
        || state.has_city_state_bonus(city.owner, c6_rules::CityState::MohenjoDaro)
    {
        500
    } else if b.is_coastal_land(city.plot) {
        300
    } else {
        200
    };
    // XP2 Growth::HasAqueduct checks the six adjacent plots even when
    // the water housing bonus comes from a player effect.
    let aqueduct = b
        .geometry()
        .neighbors_raw(city.plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .filter_map(|p| state.districts().get(b.district(p)?))
        .any(|d| {
            d.completed
                && !d.pillaged
                && rules.district(d.kind).role == c6_rules::DistrictRole::Aqueduct
        });
    let water = if aqueduct {
        (water + 200).max(600)
    } else {
        water
    };
    let start = state
        .start_era()
        .opening()
        .settlement(city.first_city_at_founding);
    let local = parts(state, city);
    let mut hundredths = water
        + state.improvement_housing(city_id)
        + 100 * (i32::from(city.engineers.housing) + start.housing + local.structure_housing);
    // Appeal changes independently of the district's operating status.
    if local.appeal_housing {
        for &did in &city.districts {
            if let Some(d) = state.districts().get(did)
                && d.completed
                && !d.pillaged
                && let bands = &rules.district(d.kind).appeal_housing
                && !bands.is_empty()
            {
                let appeal = crate::progression::parks::appeal(state, d.plot);
                if let Some((_, bonus)) = bands.iter().find(|(minimum, _)| appeal >= *minimum) {
                    hundredths += bonus * 100;
                }
            }
        }
    }
    // Declarative modifiers (governments, policies, wonders).
    let ctx = Evaluation::for_city(state, city_id);
    hundredths += ctx.sum_i32(TargetKind::City, Channel::Housing) * 100;

    hundredths.max(0) / 100
}

pub(crate) fn center_arrival<'a>(
    s: &'a GameState,
    c: &crate::state::City,
) -> Option<&'a crate::state::Unit> {
    let id = s.players().get(c.owner)?.center_arrival;
    s.units()
        .get(id)
        .filter(|u| u.owner == c.owner && u.plot == c.plot)
}

/// Retainers and martial law both test HasGarrisonedUnit on defensible
/// districts. A pillaged Encampment no longer qualifies. The city center
/// can also count a based aircraft, and the defender test has no owner filter.
pub(crate) fn garrisons<'a>(
    state: &'a GameState,
    city: &'a crate::state::City,
) -> impl Iterator<Item = &'a crate::state::Unit> {
    let rules = state.rules();
    city.districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| {
            d.completed
                && (d.plot == city.plot
                    || (!d.pillaged && d.max_hp > 0 && rules.district(d.kind).defensible))
        })
        .filter_map(move |d| crate::combat::garrison(state, d.plot, true))
}

/// XP2 Economic::GetAmenitiesNeeded, with two population per
/// amenity and no free population allowance.
pub fn amenities_needed(population: u16) -> i32 {
    i32::from(population.div_ceil(2))
}

pub(super) mod amenities;
pub use amenities::city_net_amenities;

/// Happiness grants change non-food rates only. The growth modifier
/// still uses the original tier value.
fn happiness_yield(city: &crate::state::City, net: i32) -> i32 {
    let percent = amenity_modifiers(net).1;
    if city.engineers.happiness_yields && percent > 0 {
        percent + percent / 5
    } else {
        percent
    }
}

/// XP2 happiness collection order, from Revolt through Ecstatic.
pub(crate) fn happiness_index(net: i32) -> usize {
    match net {
        ..=-7 => 0,
        -6..=-5 => 1,
        -4..=-3 => 2,
        -2..=-1 => 3,
        0..=2 => 4,
        3..=4 => 5,
        5.. => 6,
    }
}

/// (growth_percent, non_food_yield_percent) from net amenities (verified GS table).
#[inline]
pub fn amenity_modifiers(net: i32) -> (i32, i32) {
    [
        (-100, -40),
        (-100, -30),
        (-30, -20),
        (-15, -10),
        (0, 0),
        (10, 10),
        (20, 20),
    ][happiness_index(net)]
}

/// Housing growth multiplier in percent (`100`, `50`, `25`, `0`).
#[inline]
pub fn housing_growth_percent(housing: i32, pop: u16) -> i32 {
    let surplus = housing.max(0) - pop as i32;
    if surplus >= 2 {
        100
    } else if surplus == 1 {
        50
    } else if surplus >= -4 {
        25
    } else {
        0
    }
}

/// Complete recurring yields for `city_id` (in hundredths).
pub fn city_yields(state: &GameState, city_id: CityId) -> Yields {
    opening_yields(state, city_id).yields
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OpeningYields {
    pub base_nonfood_q8: [i32; 5],
    pub yields: Yields,
    pub amenities: i32,
    pub food_q8: i64,
    // Worker allocation substitutes the locked plots before food is rounded.
    nonworker_food: i32,
    food_percent: i32,
    pub production_q8: i64,
    pub income: IncomeQ8,
    pub overflow_cap_q8: i64,
}

/// Whole output, truncating after Q8 modifiers and before conversion
/// to the hundredths used by the ordinary display.
pub fn city_output_whole(state: &GameState, city: CityId) -> [i32; 6] {
    let y = opening_yields(state, city);
    [
        y.food_q8,
        y.production_q8,
        y.income.gold,
        y.income.science,
        y.income.culture,
        y.income.faith,
    ]
    .map(|x| (x >> 8) as i32)
}

impl OpeningYields {
    pub(crate) fn surplus_q8(&self, population: u16) -> i64 {
        self.food_q8 - i64::from(population) * 2 * 256
    }
}

pub(crate) fn opening_yields(state: &GameState, city_id: CityId) -> OpeningYields {
    state
        .derived()
        .parts
        .get(city_id.index())
        .and_then(Option::as_deref)
        .map_or_else(OpeningYields::default, |p| p.output)
}

/// Preview production in hundredths. Projects read the active order's
/// yield. Other previews select the requested production kind.
pub fn production_yield(
    state: &GameState,
    city: CityId,
    item: crate::state::ProductionItem,
) -> i32 {
    forecast_output(state, city, item).yields.production
}

pub(super) fn forecast_output(
    state: &GameState,
    city: CityId,
    item: crate::state::ProductionItem,
) -> OpeningYields {
    // GetTurnsLeft(project) uses the unqualified GetYield, including
    // the active order's production kind. Other previews supply a kind.
    let Some(c) = state.cities().get(city) else {
        return OpeningYields::default();
    };
    let p = parts(state, c);
    if matches!(item, crate::state::ProductionItem::Project(_))
        || c.active_order().is_some_and(|o| o.item == item)
    {
        return p.output;
    }
    calculate_output(state, c, p, Some(item))
}

fn production_kind_percent(
    ctx: &Evaluation,
    order: Option<crate::state::ProductionItem>,
    kilwa_q8: i32,
) -> i32 {
    // AddProductionSpecificYield rounds the combined city-wide factor
    // once. DoBuilds omits these modifiers for the overflow cap.
    let mut bonus = kilwa_q8;
    if order.and_then(crate::state::ProductionItem::unit).is_some() {
        bonus += ctx.production_bonus_q8(Channel::CityUnitProductionPercent);
    }
    (bonus * 100 + 128) >> 8
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CityMaintenance {
    pub buildings: i32,
    pub damaged: i32,
    pub barriers: i32,
    pub districts: i32,
    pub reported_districts: i32,
}

#[derive(Clone)]
pub(crate) struct CityParts {
    pub(crate) output: OpeningYields,
    pub(crate) regional: Yields,
    pub(crate) amenities: amenities::Amenities,
    // These three sources change independently of the city's buildings and plots.
    pub(crate) regional_amenities: i32,
    pub(crate) project_amenities: i32,
    pub(crate) garrison_amenities: i32,
    pub(crate) amenity_grants: i32,
    pub(crate) flat: Yields,
    fixed: Yields,
    structure_housing: i32,
    pub(super) maintenance: CityMaintenance,
    appeal_housing: bool,
    pub(crate) works: Yields,
    pub(crate) powered: bool,
    pub(crate) powered_amenities: i32,
    power_bonus: Yields,
    pub(crate) worked: Yields,
    pub(crate) plant_copy: i32,
    pub(crate) project_power: bool,
}
impl CityParts {
    fn local(&self) -> Yields {
        let mut y = self.fixed + self.flat + self.works + self.regional;
        if self.powered {
            y += self.power_bonus;
        }
        y
    }
}
fn parts<'a>(s: &'a GameState, c: &crate::state::City) -> &'a CityParts {
    s.derived().parts[c.id.index()]
        .as_deref()
        .expect("live city")
}
pub(crate) fn worked(s: &GameState, c: &crate::state::City, workers: &[PlotId]) -> Yields {
    let mut y = Yields::ZERO;
    for &p in workers {
        if p != c.plot {
            y += plot_yields(s, p, Some(c.owner));
        }
    }
    y
}
pub(crate) fn build_parts(state: &GameState, city: &crate::state::City) -> CityParts {
    let rules = state.rules();
    let city_id = city.id;
    let output = |p| plot_yields(state, p, Some(city.owner));
    let mut y = output(city.plot);
    let mut amenities = amenities::LocalAmenities::new(state);
    let mut maintenance = CityMaintenance::default();
    let mut structure_housing = 0;
    let mut appeal_housing = false;

    for &plot in &city.territory {
        amenities.add_plot(state, plot);
        if let Some(kind) = state.board().operating_wonder(plot) {
            structure_housing += rules.wonder(kind).housing;
            amenities.base += rules.wonder(kind).amenities;
            y += rules.wonder(kind).yields;
        }
    }
    // Operating buildings.
    for bi in city.buildings.iter_ones() {
        let b = &rules.buildings[bi];
        if city.pillaged_buildings.contains(bi) {
            if !b.blocks_coastal_flooding {
                maintenance.damaged += b.maintenance;
            }
        } else {
            if b.blocks_coastal_flooding {
                maintenance.barriers += 1;
            } else {
                maintenance.buildings += b.maintenance;
            }
            structure_housing += b.housing.max(0);
            if b.regional.is_none() {
                amenities.base += b.amenities;
                amenities.powered += b.powered_amenities;
                y += buildings::intrinsic(state, city, b);
            }
        }
    }

    let ctx = Evaluation::for_city(state, city_id);
    let (flat, mut power_bonus) = ctx.city_flat_yields();
    let mut plant_copy = 0;
    let mut specialties = 0;
    // HasDistrict and AreAllPillaged may refer to different instances.
    // Charge once per qualifying kind, report every intact completion.
    let mut completed = c6_core::BitMask64::EMPTY;
    let mut intact = c6_core::BitMask64::EMPTY;
    // The population policy adjusts buildings independently of district
    // damage. A pillaged district supplies no adjacency for the second tier.
    for &did in &city.districts {
        if let Some(d) = state.districts().get(did) {
            if !d.pillaged {
                intact.insert(d.kind.index());
            }
            if !d.completed {
                continue;
            }
            completed.insert(d.kind.index());
            let mut ctx = Evaluation::for_city(state, city_id);
            ctx.plot = Some(d.plot);
            let (raw, adj) = if d.pillaged {
                (Yields::ZERO, Yields::ZERO)
            } else {
                districts::output(d, ctx)
            };
            let role = rules.district(d.kind).role;
            use c6_rules::DistrictRole::*;
            let boost = buildings::policy_percent(ctx, role, raw);
            if boost != 0 {
                for bi in city
                    .buildings
                    .iter_ones()
                    .filter(|&i| !city.pillaged_buildings.contains(i))
                {
                    let b = &rules.buildings[bi];
                    if rules.district(b.district).role == role {
                        y += buildings::policy_bonus(state, &ctx, b, boost, &mut power_bonus);
                    }
                }
            }
            if d.pillaged {
                continue;
            }
            if role == Aqueduct
                && state
                    .board()
                    .geometry()
                    .neighbors_raw(d.plot)
                    .into_iter()
                    .any(|p| {
                        p.is_some()
                            && state.board().feature(p) == c6_rules::Feature::GeothermalFissure
                    })
            {
                amenities.base += 1;
            }
            let district = rules.district(d.kind);
            maintenance.reported_districts += district.maintenance;
            structure_housing += district.housing;
            appeal_housing |= !district.appeal_housing.is_empty();
            specialties += i32::from(district.specialty);
            // Buildings::GetYieldChange copies the full operating district
            // yield (base plus modified adjacency), before city modifiers.
            if matches!(role, Campus | IndustrialZone | Harbor) {
                use c6_rules::DistrictCopy::*;
                for i in city.buildings.iter_ones() {
                    let b = &rules.buildings[i];
                    if let Some(copy) = &b.district_copy
                        && rules.district(b.district).role == role
                        && !city.pillaged_buildings.contains(i)
                    {
                        match copy {
                            ScienceToFaith => y.faith += adj.science,
                            GoldToProduction => y.production += adj.gold,
                            ProductionToProduction => plant_copy = adj.production,
                        }
                    }
                }
            }
            y += adj;
        }
    }

    completed.0 &= intact.0;
    for i in completed.iter_ones() {
        maintenance.districts += rules.districts[i].maintenance;
    }

    // The internal district exists from the start of wonder construction.
    for &(_, plot) in &city.wonder_districts {
        let mut ctx = Evaluation::for_city(state, city_id);
        ctx.plot = Some(plot);
        y += ctx.sum_yields(TargetKind::City, Channel::DistrictYieldFlat);
    }

    if specialties > 0 {
        y.faith += 100 * specialties * ctx.sum_i32(TargetKind::City, Channel::FaithPerDistrict);
    }

    let powered = super::power::fully_powered(state, city);
    let powered_amenities = amenities.powered;
    let (mut amenities, amenity_grants, garrison_amenities) =
        amenities::local_amenities(state, city, amenities);
    if powered {
        amenities.non_luxury += powered_amenities;
    }
    let project_amenities = city
        .district_activity(rules)
        .map_or(0, |a| i32::from(a.amenities));
    let regional_amenities = super::regional::amenities(state, city);
    amenities.non_luxury += project_amenities + regional_amenities;
    CityParts {
        output: OpeningYields::default(),
        regional: super::regional::yields(state, city, plant_copy),
        amenities,
        regional_amenities,
        project_amenities,
        garrison_amenities,
        amenity_grants,
        flat,
        fixed: y,
        structure_housing,
        maintenance,
        appeal_housing,
        works: crate::progression::works::owner_output(state, city).0,
        powered,
        powered_amenities,
        power_bonus,
        worked: worked(state, city, &city.worked_plots),
        plant_copy,
        project_power: city.powered_by_project(rules),
    }
}

pub(super) fn food_surplus(s: &GameState, c: &crate::state::City, workers: &[PlotId]) -> i64 {
    let output = &parts(s, c).output;
    let food = output.nonworker_food + worked(s, c, workers).food;
    rate(
        ticks(food) + i64::from(s.derived().trade.total(c.id).food),
        output.food_percent,
    ) - i64::from(c.population) * 2 * 256
}

pub(crate) fn calculate_output(
    state: &GameState,
    city: &crate::state::City,
    parts: &CityParts,
    order: Option<crate::state::ProductionItem>,
) -> OpeningYields {
    let city_id = city.id;
    let ctx = Evaluation::for_city(state, city_id);
    let routes = state.derived().trade.total(city.id);
    let mut y = parts.local() + parts.worked;
    let ethiopia = state
        .players()
        .get(city.owner)
        .is_some_and(|p| p.leader == Some(c6_rules::Leader::MenelikII));
    if ethiopia {
        y.faith += 100 * crate::modifiers::resource_faith(state, city);
    }
    let idle = usize::from(city.population).saturating_sub(city.worked_plots.len());
    y.gold += idle as i32 * 50;
    let (envoys, kilwa, kilwa_q8) =
        state.derived().envoys[city.owner.index()].yields(state, city, order);
    let production = y.production;
    y += envoys;
    let mut extra = ctx.sum_yields(TargetKind::City, Channel::LocalYieldPercent);
    if let Some(player) = state.players().get(city.owner)
        && let Some(g) = player
            .governor_at(city.id)
            .filter(|&g| player.is_established(g))
    {
        match player.leader {
            Some(c6_rules::Leader::Seondeok) => {
                let bonus = 3 * i32::from(player.governor_title_count(g));
                extra.science += bonus;
                extra.culture += bonus;
            }
            Some(c6_rules::Leader::Lautaro) => {
                let bonus = if city.original_owner == city.owner {
                    5
                } else {
                    15
                };
                extra.production += bonus;
                extra.culture += bonus;
            }
            _ => {}
        }
    }
    // XP2 combines local, production-kind, happiness and loyalty modifiers
    // in one attribute, then clamps the combined percentage once.
    let amenities = city_net_amenities(state, city_id);
    let amenity_pct = happiness_yield(city, amenities);
    let non_food_pct = amenity_pct + ctx.sum_i32(TargetKind::City, Channel::YieldPercent);
    // Quantize the per-citizen grant before multiplying by population.
    let production_ticks = i64::from(routes.production)
        + i64::from(city.population)
            * i64::from(ctx.sum_i32(TargetKind::City, Channel::ProductionPerCitizenQ8));
    let overflow_cap_q8 = rate(
        ticks(production) + production_ticks,
        extra.production + non_food_pct,
    );
    let kind_pct = production_kind_percent(&ctx, order, kilwa_q8);
    let extra = extra + kilwa;
    let production_q8 = rate(
        ticks(y.production) + production_ticks,
        extra.production + non_food_pct + kind_pct,
    );
    // XP2 divides once for the whole population. Project credits and
    // transport efficiency already carry ticks. Sum before applying rates.
    use c6_rules::ProjectYield::*;
    let project = |k: c6_rules::ProjectYield| i64::from(city.project_yields_q8[k as usize]);
    let mut income = IncomeQ8::flat(y);
    income.gold += project(Gold) + i64::from(routes.gold);
    income.science +=
        project(Science) + i64::from(routes.science) + ticks(i32::from(city.population) * 50);
    income.culture +=
        project(Culture) + i64::from(routes.culture) + ticks(i32::from(city.population) * 30);
    income.faith += project(Faith) + i64::from(routes.faith);
    let base_nonfood_q8 = [
        ticks(y.production) + production_ticks,
        income.gold,
        income.science,
        income.culture,
        income.faith,
    ]
    .map(|x| x as i32);
    income.modify(
        extra,
        non_food_pct,
        ethiopia && state.board().is_hills(city.plot),
    );
    y = income.hundredths(y);
    let nonworker_food = y.food - parts.worked.food;
    let food_q8 = rate(ticks(y.food) + i64::from(routes.food), extra.food);
    y.food = (food_q8 * 100 / 256) as i32;
    // Display the same modified ticks as the construction queue. Applying
    // the rate again in hundredths can round a fractional route up.
    y.production = (production_q8 * 100 / 256) as i32;

    OpeningYields {
        base_nonfood_q8,
        yields: y,
        amenities,
        food_q8,
        nonworker_food,
        food_percent: extra.food,
        production_q8,
        income,
        overflow_cap_q8,
    }
}

/// XP2 evaluates improvement adjacencies for the current owner of the
/// improved tile. The neighboring improvements may belong to other players.
/// The same improvement contribution drives worked plots and Flight tourism.
fn improvement_yields(
    state: &GameState,
    plot: PlotId,
    owner: Option<PlayerId>,
    def: &c6_rules::ImprovementDef,
) -> Yields {
    use c6_core::ImprovementKind as I;
    let b = state.board();
    let neighbors = || {
        b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
    };
    let district = |k| {
        neighbors().any(|n| {
            b.district(n)
                .and_then(|id| state.districts().get(id))
                .is_some_and(|d| d.kind == k && d.completed && !d.pillaged)
        })
    };
    let mut y = def.yields;
    match def.kind {
        I::Stepwell => {
            if neighbors()
                .any(|p| b.improvement(p) == Some(I::Farm) && !b.is_improvement_pillaged(p))
            {
                y.food += 100;
            }
            if district(c6_core::DistrictKind::HolySite) {
                y.faith += 100;
            }
        }
        I::TerraceFarm if b.has_fresh_water(plot) && !district(c6_core::DistrictKind::Aqueduct) => {
            y.production += 100
        }
        I::Chateau => {
            if b.has_any_river(plot) {
                y.gold += 200;
            }
            let flight = owner
                .and_then(|id| state.players().get(id))
                .is_some_and(|p| p.has_tech(c6_core::TechKind::Flight));
            y.culture += neighbors()
                .filter(|&p| state.completed_wonder_at(p).is_some())
                .count() as i32
                * if flight { 200 } else { 100 };
        }
        I::Ziggurat if b.has_any_river(plot) => y.culture += 100,
        I::Chemamull => {
            y.culture += 100 * (crate::progression::parks::appeal(state, plot) * 75 / 100)
        }
        I::Mission
            if owner
                .and_then(|id| state.cities().get(state.players().get(id)?.capital))
                .is_some_and(|c| b.continent(c.plot) != b.continent(plot)) =>
        {
            y += Yields::whole(1, 1, 0, 0, 0, 2)
        }
        I::OpenAirMuseum => {
            if let Some(p) = owner.and_then(|id| state.players().get(id)) {
                let terrain = p
                    .cities
                    .iter()
                    .filter_map(|&id| state.cities().get(id))
                    .fold(0u8, |mask, c| mask | (1 << b.terrain(c.plot) as u8));
                y.culture += 200 * terrain.count_ones() as i32;
            }
        }
        _ => {}
    }
    y += improvement_adjacency(state, plot, def);
    if let Some(player) = owner.and_then(|id| state.players().get(id)) {
        use c6_rules::resources::YieldRequirement::*;
        for &(requirement, bonus) in &def.bonus_yields {
            if match requirement {
                Tech(t) => player.has_tech(t),
                Civic(c) => player.has_civic(c),
            } {
                y += bonus;
            }
        }
    }
    if def.production_civic.is_some_and(|civic| {
        owner
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.has_civic(civic))
    }) {
        y.production += 100;
    }
    if !def.district_yields.is_empty() {
        let board = state.board();
        for adjacent in board
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            // A named adjacency row tests the precise district type across
            // any border. Pillaged and incomplete districts do not count.
            if let Some(d) = board
                .district(adjacent)
                .and_then(|id| state.districts().get(id))
                && d.completed
                && !d.pillaged
                && let Some((_, amount)) =
                    def.district_yields.iter().find(|(kind, _)| d.kind == *kind)
            {
                y += *amount;
            }
        }
    }
    y
}

pub(super) fn adjacency_active(
    owner: &crate::state::Player,
    row: &c6_rules::ImprovementAdjacency,
) -> bool {
    use c6_rules::resources::YieldRequirement;
    let known = |progress| match progress {
        YieldRequirement::Tech(t) => owner.has_tech(t),
        YieldRequirement::Civic(c) => owner.has_civic(c),
    };
    row.required_progress.is_none_or(known) && !row.obsolete.is_some_and(known)
}

pub(super) fn matches_resource(
    source: c6_rules::ImprovementNeighbor,
    class: c6_rules::ResourceClass,
    water: bool,
) -> bool {
    use c6_rules::ImprovementNeighbor::*;
    match source {
        SeaResource => water && class != c6_rules::ResourceClass::Artifact,
        Resource(required) => class == required,
        _ => false,
    }
}

pub fn improvement_adjacency(
    state: &GameState,
    plot: PlotId,
    def: &c6_rules::ImprovementDef,
) -> Yields {
    improvement_adjacency_with_site(state, plot, def, None)
}

/// Evaluate an added district without placing it. Each adjacency row is
/// divided separately before and after the change.
pub fn improvement_adjacency_with_site(
    state: &GameState,
    plot: PlotId,
    def: &c6_rules::ImprovementDef,
    added: Option<(PlotId, c6_core::DistrictKind)>,
) -> Yields {
    let rules = state.rules();
    if def.adjacency.is_empty() {
        return Yields::ZERO;
    }
    let b = state.board();
    let Some(owner) = b.owner(plot).and_then(|p| state.players().get(p)) else {
        return Yields::ZERO;
    };
    let mut y = Yields::ZERO;
    use c6_rules::ImprovementNeighbor::*;
    let neighbors = || {
        b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
    };
    for row in &def.adjacency {
        if !adjacency_active(owner, row) {
            continue;
        }
        // Feature and district rows are rounded independently. The Moai's
        // two plot modifiers are predicates, each payable once.
        let n = match row.neighbor {
            OnFeature(f) => usize::from(b.feature(plot) == f),
            // PlotAdjacentBuildingTypeMatches checks location and damage
            // in each adjacent plot's own city, without an owner filter.
            AdjacentBuilding(k) => usize::from(neighbors().any(|p| {
                b.city_owner(p)
                    .and_then(|id| state.cities().get(id))
                    .is_some_and(|city| {
                        city.building_plot(k) == Some(p)
                            && !city.pillaged_buildings.contains(k.index())
                    })
            })),
            AdjacentWonder => usize::from(neighbors().any(|p| b.operating_wonder(p).is_some())),
            Coastal => usize::from(neighbors().any(|p| b.terrain(p) == c6_rules::Terrain::Coast)),
            // PlotAdjacentResourceClassTypeMatches tests the actual deposit
            // once. Ordinary adjacency rows below count revealed deposits.
            AnyAdjacentResource(class) => usize::from(neighbors().any(|p| {
                b.resource(p)
                    .is_some_and(|k| rules.resource(k).class == class)
            })),
            VolcanicSoilNearby => usize::from(
                neighbors()
                    .chain(std::iter::once(plot))
                    .any(|p| b.feature(p) == c6_rules::Feature::VolcanicSoil),
            ),
            source => neighbors()
                .filter(|&p| match source {
                    Improvement(k) => b.improvement(p) == Some(k) && !b.is_improvement_pillaged(p),
                    Hills => b.is_hills(p),
                    TerrainMask(mask) => mask & (1u8 << b.terrain(p) as u8) != 0,
                    Feature(f) => b.feature(p) == f,
                    SeaResource | Resource(_) => b.resource(p).is_some_and(|k| {
                        let res = rules.resource(k);
                        let known = owner.plot_knowledge(p);
                        matches_resource(source, res.class, b.terrain(p).is_water())
                            && known.discovered
                            && known.reports(state, owner, res)
                    }),
                    OwnedDistrict if added.is_some_and(|(site, _)| site == p) => true,
                    District(k) if added == Some((p, k)) => true,
                    OwnedDistrict | District(_) => b
                        .district(p)
                        .and_then(|id| state.districts().get(id))
                        .is_some_and(|d| {
                            d.completed
                                && !d.pillaged
                                && match source {
                                    District(k) => d.kind == k,
                                    _ => b.owner(p) == Some(owner.id),
                                }
                        }),
                    OnFeature(_)
                    | AdjacentBuilding(_)
                    | AdjacentWonder
                    | Coastal
                    | VolcanicSoilNearby
                    | AnyAdjacentResource(_) => unreachable!(),
                })
                .count(),
        };
        for _ in 0..n / usize::from(row.required) {
            y += row.yields;
        }
    }
    y
}
