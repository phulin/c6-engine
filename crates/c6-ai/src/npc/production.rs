//! Minor city production, development and purchases via standard commands.
mod military;
mod savings;
mod values;
use super::{Activation, Sighting, value};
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
    active: &mut Activation,
    accounts: &mut Vec<Savings>,
    memory: &[Sighting],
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
        if let Some(order) = city_order(v, c, minor, budget, memory, active) {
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

fn buy(
    v: &PlayerView<'_>,
    budget: &mut Savings,
    city: CityId,
    item: ProductionItem,
    emergency: bool,
) -> Option<CityOrder> {
    let price = v.gold_purchase_cost(city, item)?;
    (price <= v.player().gold && budget.spend(price, emergency))
        .then_some(CityOrder::PurchaseGold { city, item })
}

fn city_order(
    v: &PlayerView<'_>,
    c: &City,
    minor: bool,
    budget: &mut Savings,
    memory: &[Sighting],
    active: &mut Activation,
) -> Option<CityOrder> {
    use ProductionItem::*;
    let city = c.id;
    let idle = c.queue.is_empty();
    if idle && !budget.reviewed.contains(&city) {
        budget.reviewed.push(city)
    }
    if !idle && !minor {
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
                    && let Some(score) = active.builder_request(v, city)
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
    }
    if !idle {
        if military.defensive && !budget.reviewed.contains(&city) && must_clear(v, c, &eval, active)
        {
            // RemoveAll is represented by canceling from the tail, so no
            // successor can become current between individual orders.
            return Some(CityOrder::CancelProduction {
                city,
                index: c.queue.len() - 1,
            });
        }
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
        && let Some((score, item)) = active.district_request(v, city, &military)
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

use c6_core::{DistrictKind, PlayerId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct DistrictGoal {
    owner: PlayerId,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    value: i32,
    since: u32,
}
impl DistrictGoal {
    fn item(self) -> ProductionItem {
        ProductionItem::District {
            kind: self.kind,
            plot: self.plot,
        }
    }
    fn active(self, v: &PlayerView<'_>) -> bool {
        if self.owner != v.actor() {
            return true;
        }
        if v.production_cost(self.city, self.item()).is_some() {
            return true;
        }
        let d = v.rules().district(self.kind);
        let p = v.player();
        let underway = d.prereq_tech.is_some() && d.prereq_tech == p.current_tech
            || d.prereq_civic.is_some() && d.prereq_civic == p.current_civic;
        (underway || v.turn().saturating_sub(self.since) < 8)
            && v.district_forecast_cost(self.city, self.kind, self.plot)
                .is_some()
    }
}

impl Activation {
    pub fn district_goals(&self, v: &PlayerView<'_>) -> Vec<(DistrictKind, PlotId, i32)> {
        self.districts
            .iter()
            .filter(|g| g.owner == v.actor() && g.active(v))
            .map(|g| (g.kind, g.plot, g.value))
            .collect()
    }
    fn district_request(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
        military: &Military,
    ) -> Option<(i32, ProductionItem)> {
        let goal = self
            .districts
            .iter()
            .find(|g| g.owner == v.actor() && g.city == city)?;
        if military.defensive && !v.rules().district(goal.kind).defensible {
            return None;
        }
        v.production_cost(city, goal.item())?;
        Some((goal.value, goal.item()))
    }
}

// GetBestDistrict considers bids above the old value. Only the winner
// attempts ReservePlot and has to beat the incumbent by over 20.
fn replaces(offer: i32, held: i32) -> bool {
    offer / 256 > held / 256 + 20
}
pub(super) fn plan(v: &PlayerView<'_>, active: &mut Activation, rng: &mut Rng) {
    active.districts.retain_mut(|g| {
        if g.owner != v.actor() {
            return true;
        }
        let d = v.rules().district(g.kind);
        if d.prereq_tech.is_some() && d.prereq_tech == v.player().current_tech
            || d.prereq_civic.is_some() && d.prereq_civic == v.player().current_civic
        {
            g.since = v.turn()
        }
        g.active(v)
    });
    for (city, c) in v.owned_cities() {
        let site = if let Some(g) = active
            .districts
            .iter()
            .find(|g| g.owner == v.actor() && g.city == city)
        {
            Some(g.plot)
        } else if let Some(g) = district(v, c, active.reservation(v, city), rng) {
            active.districts.push(g);
            Some(g.plot)
        } else {
            None
        };
        active.reserve_worker(v, city, site);
    }
}

fn district(
    v: &PlayerView<'_>,
    c: &City,
    worker: Option<(PlotId, i32)>,
    rng: &mut Rng,
) -> Option<DistrictGoal> {
    let military = Military::default();
    let eval = Evaluation::new(v, c, &military);
    let favored = v.player().city_state.map(|k| specialty(k.category()));
    let mut candidates: Vec<_> = v
        .rules()
        .districts
        .iter()
        .filter(|d| {
            Some(d.role) == favored
                || matches!(d.role, DistrictRole::Harbor | DistrictRole::Neighborhood)
        })
        .collect();
    candidates.sort_unstable_by_key(|d| d.collection_index);
    let mut best: Option<DistrictGoal> = None;
    for plot in v.city_radius(c.id).filter(|p| c.territory.contains(p)) {
        for d in &candidates {
            let kind = d.kind;
            let item = ProductionItem::District { kind, plot };
            if let Some(value) = eval.district(kind, plot, item, Some(d.role) == favored)
                && worker.is_none_or(|(site, score)| site != plot || value > score / 256 * 256)
                && best
                    .is_none_or(|old| value > old.value || value == old.value && rng.below(2) != 0)
            {
                best = Some(DistrictGoal {
                    owner: v.actor(),
                    city: c.id,
                    kind,
                    plot,
                    value,
                    since: v.turn(),
                });
            }
        }
    }
    best.filter(|g| worker.is_none_or(|(site, score)| site != g.plot || replaces(g.value, score)))
}

fn must_clear(v: &PlayerView<'_>, c: &City, eval: &Evaluation<'_>, active: &Activation) -> bool {
    use ProductionItem::*;
    let Some(order) = c.active_order() else {
        return false;
    };
    let now = match order.item {
        Unit(k) | Formation { kind: k, .. } => {
            let u = v.rules().unit(k);
            // An ordinary military build without a managed contract is retained.
            return !u.is_combat() && (u.melee == 0 || u.bombard > 0);
        }
        Building(k) | RepairBuilding(k) => {
            if v.rules().building(k).defense == 0 {
                return true;
            }
            eval.building(k, order.item)
        }
        District { kind, plot } => {
            if !v.rules().district(kind).defensible {
                return true;
            }
            eval.district(
                kind,
                plot,
                order.item,
                v.player()
                    .city_state
                    .is_some_and(|k| specialty(k.category()) == v.rules().district(kind).role),
            )
        }
        RepairDistrict(id) => {
            return v
                .own_district(id)
                .is_some_and(|d| !v.rules().district(d.kind).defensible);
        }
        Project(_) => return true,
        Wonder { .. } => return false,
    }
    .unwrap_or(0)
    .max(0);
    let required = now + now.max(80 * 256);
    active
        .builder_request(v, c.id)
        .is_some_and(|score| score >= required)
        || active.districts.iter().any(|g| {
            g.city == c.id
                && g.owner == v.actor()
                && g.item() != order.item
                && g.value >= required
                && v.production_cost(c.id, g.item()).is_some()
        })
        || v.iter_city_construction(c.id).any(|item| match item {
            Building(k) if item != order.item => eval
                .building(k, item)
                .is_some_and(|score| score >= required),
            Unit(k) => eval.unit(k).is_some_and(|score| score > required),
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn district_worker_reservation_requires_more_than_twenty_whole_points() {
        assert!(!super::replaces(120 * 256 + 255, 100 * 256));
        assert!(super::replaces(121 * 256, 100 * 256 + 255));
    }
}
