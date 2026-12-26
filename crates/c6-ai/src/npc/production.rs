//! Minor city production, development and purchases via standard commands.
mod military;
mod savings;
mod values;
use super::{Sighting, tactics::workers, value};
use c6_core::{CityId, PlotId, Rng, UnitKind};
use c6_rules::{CityStateCategory, DistrictRole, MilitaryFormation, UnitClass};
use c6_sim::{CityOrder, Command};
use c6_state::{CitizenFocus, City, PlayerKind, ProductionItem};
use c6_view::PlayerView;
use military::Military;
pub use savings::Savings;
use values::Evaluation;

pub(super) fn choose(
    v: &PlayerView<'_>,
    accounts: &mut Vec<Savings>,
    memory: &[Sighting],
    rng: &mut Rng,
) -> Option<Command> {
    if v.player().cities.is_empty() {
        return None;
    }
    let minor = v.player().kind == PlayerKind::CityState;
    let index = v.actor().index();
    if accounts.len() <= index {
        accounts.resize_with(index + 1, Savings::default);
    }
    let budget = &mut accounts[index];
    let first = budget.start(
        v.turn(),
        if minor { v.player().gold } else { 0 },
        v.has_great_people_available(),
    );
    // Control::Manager activates Economic (priority 3) before Military
    // (priority 2), and runs the city build loop only after activation.
    if first {
        military::observe(v, budget, memory);
    }
    if first
        && minor
        && let Some(order) = military::upgrade(v, budget, memory)
    {
        return Some(Command::Unit(order));
    }
    for (id, c) in v.owned_cities() {
        if budget.managed.contains(&id) {
            continue;
        }
        // Reassignment can reverse the food-surplus comparison immediately.
        if !budget.focused.contains(&id) {
            budget.focused.push(id);
            if let Some(focus) = growth(v, c) {
                return Some(Command::City(CityOrder::SetCitizenFocus {
                    city: id,
                    focus,
                }));
            }
        }
        if let Some(order) = city_order(v, c, minor, budget, memory, rng) {
            return Some(Command::City(order));
        }
        budget.managed.push(id);
    }
    None
}

fn growth(v: &PlayerView<'_>, c: &City) -> Option<CitizenFocus> {
    let (mut favored, mut disfavored) = c.citizen_focus.masks();
    let population = i32::from(c.population);
    let want =
        v.city_yields(c.id).food - 200 * population < 100 && v.city_housing(c.id)? > population;
    if favored.food == want {
        return None;
    }
    favored.food = want;
    if want {
        disfavored.food = false;
    }
    Some(CitizenFocus::Custom {
        favored,
        disfavored,
    })
}

fn builder_request(v: &PlayerView<'_>, city: CityId) -> Option<i32> {
    let builder = v.stock_ids().builder;
    if v.owned_units()
        .any(|(_, u)| u.kind == builder && u.charges > 0)
        || v.owned_cities()
            .any(|(_, c)| c.queue.iter().any(|o| o.item.unit() == Some(builder)))
    {
        return None;
    }
    workers::best_task(v, city)
        .map(|(_, score)| score)
        .filter(|&x| x > 0)
}

fn buy(
    v: &PlayerView<'_>,
    budget: &mut Savings,
    city: CityId,
    item: ProductionItem,
    emergency: bool,
) -> Option<CityOrder> {
    let price = v.gold_purchase_cost(city, item)?;
    (price <= v.player().gold && budget.spend(price, false, emergency))
        .then_some(CityOrder::PurchaseGold { city, item })
}

fn city_order(
    v: &PlayerView<'_>,
    c: &City,
    minor: bool,
    budget: &mut Savings,
    memory: &[Sighting],
    rng: &mut Rng,
) -> Option<CityOrder> {
    use ProductionItem::*;
    let city = c.id;
    let idle = c.queue.is_empty();
    if !idle && (!minor || v.player().gold <= 0) {
        return None;
    }
    let military = Military::assess(v, c, memory, budget);
    let mut worker = None;
    let mut defense = None;
    let mut selected = None;
    let mut unit_value = i32::MIN;
    let mut project_value = if military.defensive { 0 } else { i32::MIN };
    let mut best_building = None;
    let eval = Evaluation::new(v, c, &military);
    for item in v.iter_city_construction(city) {
        match item {
            Unit(k) if k == v.stock_ids().builder => {
                if minor
                    && !military.defensive
                    && let Some(score) = builder_request(v, city)
                {
                    worker = Some((score, item));
                }
            }
            Unit(k) => {
                let def = v.rules().unit(k);
                if !def.is_combat()
                    || matches!(
                        def.promotion_class,
                        UnitClass::Recon | UnitClass::GiantDeathRobot | UnitClass::NavalCarrier
                    )
                    || def.build_charges
                {
                    continue;
                }
                if minor && military.threat.is_some() {
                    let key = (
                        military.efficiencies(v, def),
                        std::cmp::Reverse(def.collection_index),
                    );
                    if defense.is_none_or(|(score, _)| key > score) {
                        defense = Some((key, item));
                    }
                }
                if idle && let Some(score) = eval.unit(k) {
                    unit_value = unit_value.max(score);
                    select(
                        &mut selected,
                        score,
                        1,
                        u16::from(def.collection_index),
                        item,
                    );
                }
            }
            Building(k) | RepairBuilding(k) => {
                let def = v.rules().building(k);
                if c.queue.iter().any(|q| q.item == item)
                    || (military.defensive && def.defense <= 0 && def.outer_defense_hp <= 0)
                {
                    continue;
                }
                if let Some(score) = eval.building(k, item) {
                    select(&mut selected, score, 2, def.collection_index, item);
                    if matches!(item, Building(_)) {
                        select(&mut best_building, score, 2, def.collection_index, item);
                    }
                }
            }
            RepairDistrict(id) if idle => {
                if let Some(d) = v.own_district(id)
                    && let Some(score) = eval.district(d.kind, d.plot, item, false)
                {
                    select(
                        &mut selected,
                        score,
                        3,
                        u16::from(v.rules().district(d.kind).collection_index),
                        item,
                    );
                }
            }
            _ => {}
        }
    }
    // CityBuild::DoTurn permits spending the entire balance on defenders.
    if let Some((_, item)) = defense
        && let Some(order) = buy(v, budget, city, item, true)
    {
        return Some(order);
    }
    if let Some((_, item)) = worker
        && let Some(order) = buy(v, budget, city, item, false)
    {
        return Some(order);
    }
    if minor && v.player().gold > 0 {
        if let Some((score, _, _, item)) = best_building
            && let Some(price) = v.gold_purchase_cost(city, item)
            && i64::from(score) >= price * 256 / 800
            && let Some(order) = buy(v, budget, city, item, false)
        {
            return Some(order);
        }
        if !budget.bought_plot.contains(&city) {
            budget.bought_plot.push(city);
            if let Some((plot, price)) = best_plot(v, city)
                && price <= v.player().gold
                && budget.spend(price, true, false)
            {
                return Some(CityOrder::PurchasePlot { city, plot });
            }
        }
    }
    if !idle {
        return None;
    }
    if !military.defensive {
        for item in v.iter_city_projects(city) {
            if let Project(k) = item
                && let Some(score) = eval.project(k)
            {
                project_value = project_value.max(score);
                select(
                    &mut selected,
                    score,
                    0,
                    v.rules().project(k).collection_index,
                    item,
                );
            }
        }
    }
    // District and improvement requests compete as managed contracts.
    // They may trail a unit by one point but must match a project.
    let mut contract = worker;
    if minor
        && let Some((score, item)) = district(v, c, &eval, rng)
        && contract.is_none_or(|(s, _)| score > s)
    {
        contract = Some((score, item));
    }
    if let Some((score, item)) = contract
        && score >= unit_value.saturating_sub(256)
        && score >= project_value
    {
        return Some(CityOrder::SetProduction { city, item });
    }
    let mut item = selected?.3;
    if let Unit(kind) = item {
        for rank in [MilitaryFormation::Army, MilitaryFormation::Corps] {
            if v.production_cost(city, Formation { kind, rank }).is_some() {
                item = Formation { kind, rank };
                break;
            }
        }
    }
    Some(CityOrder::SetProduction { city, item })
}

// Collection order wins ties within each class. Equal class maxima use
// building, unit, project order in CityBuild::QueueNextBuild.
type Choice = (i32, u8, std::cmp::Reverse<u16>, ProductionItem);
fn select(best: &mut Option<Choice>, score: i32, class: u8, index: u16, item: ProductionItem) {
    let key = (score, class, std::cmp::Reverse(index));
    if best.is_none_or(|(s, c, i, _)| key > (s, c, i)) {
        *best = Some((score, class, std::cmp::Reverse(index), item));
    }
}

fn specialty(category: CityStateCategory) -> DistrictRole {
    use CityStateCategory::*;
    match category {
        Scientific => DistrictRole::Campus,
        Religious => DistrictRole::HolySite,
        Trade => DistrictRole::CommercialHub,
        Cultural => DistrictRole::TheaterSquare,
        Militaristic => DistrictRole::Encampment,
        Industrial => DistrictRole::IndustrialZone,
    }
}

/// Best currently buildable district value before tactical exclusions.
/// Worker planners compare this with their improvement value.
pub(super) fn district_value(v: &PlayerView<'_>, city: CityId, plot: PlotId) -> Option<i32> {
    let (_, c) = v.owned_cities().find(|(id, _)| *id == city)?;
    let military = Military::default();
    let eval = Evaluation::new(v, c, &military);
    district_candidates(v, city)
        .filter_map(|(kind, favored)| {
            eval.district(kind, plot, ProductionItem::District { kind, plot }, favored)
        })
        .max()
}

fn district_candidates<'a>(
    v: &'a PlayerView<'_>,
    city: CityId,
) -> impl Iterator<Item = (c6_core::DistrictKind, bool)> + 'a {
    let favored = v.player().city_state.map(|k| specialty(k.category()));
    // MinorCivDistricts rejects all specialties except the category
    // override and Harbor. Neighborhood is absent from the deny list.
    v.iter_district_sites(city).filter_map(move |item| {
        let ProductionItem::District { kind, .. } = item else {
            return None;
        };
        let def = v.rules().district(kind);
        let preferred = Some(def.role) == favored;
        (preferred || matches!(def.role, DistrictRole::Harbor | DistrictRole::Neighborhood))
            .then_some((kind, preferred))
    })
}

fn district(
    v: &PlayerView<'_>,
    c: &City,
    eval: &Evaluation<'_>,
    rng: &mut Rng,
) -> Option<(i32, ProductionItem)> {
    let mut candidates: Vec<_> = district_candidates(v, c.id).collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_unstable_by_key(|&(kind, _)| v.rules().district(kind).collection_index);
    let mut best = None;
    for plot in v.city_radius(c.id).filter(|p| c.territory.contains(p)) {
        for &(kind, favored) in &candidates {
            let item = ProductionItem::District { kind, plot };
            if let Some(score) = eval.district(kind, plot, item, favored)
                && best.is_none_or(|(old, _)| score > old || (score == old && rng.below(2) != 0))
            {
                best = Some((score, item));
            }
        }
    }
    best
}

fn best_plot(v: &PlayerView<'_>, city: CityId) -> Option<(PlotId, i64)> {
    let mut best = None;
    let mut best_score = 0;
    let mut featured = false;
    for plot in v.city_radius(city) {
        let Some(p) = v.remembered_plot(plot) else {
            continue;
        };
        if p.resource.is_none() {
            continue;
        }
        let Some(price) = v.plot_purchase_cost(city, plot) else {
            continue;
        };
        let feature = p.feature != c6_rules::Feature::None;
        let resource = v.rules().resource(p.resource);
        let kind = resource.improvement_on(p.terrain);
        let score = v
            .rules()
            .improvements
            .get(kind.index())
            .map_or(0, |d| value::normalize(d.yields));
        if best.is_none() || (featured && !feature) || score > best_score {
            if best.is_some() {
                best_score = score;
            }
            featured = feature;
            best = Some((plot, price));
        }
    }
    best
}
