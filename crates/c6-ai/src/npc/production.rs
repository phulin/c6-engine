//! Minor city production, development and purchases via standard commands.
mod military;
mod savings;
mod trade;
mod values;
use super::{Contracts, Sighting, development::Research, value};
use c6_core::{CityId, PlotId, Rng, UnitKind};
use c6_rules::{CityStateCategory, DistrictRole, MilitaryFormation, UnitClass};
use c6_sim::{CityOrder, Command};
use c6_state::{CitizenFocus, City, PlayerKind, ProductionItem};
use c6_view::PlayerView;
pub(super) use military::Military;
pub use savings::Savings;
pub(super) use values::Evaluation;

/// A seat resumes at its pending city after every returned command. The city
/// list is stable through production, including purchases and queue changes.
/// Keep balances in Savings and retire this cursor at activation reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum EconomicActivation {
    #[default]
    Allocate,
    Trade(usize),
    Upgrade,
    Focus(usize),
    Review(usize),
    Fill(usize),
    // CanTrain may allow a unit that OnNewFrontUnit discards. CityBuild
    // issues one idle order per city, even if the queue remains empty.
    Ordered(usize),
    Complete,
}

pub(super) fn choose(
    v: &PlayerView<'_>,
    active: &mut Contracts,
    budget: &mut Savings,
    memory: &[Sighting],
    prior_techs: c6_core::BitMask128,
    step: &mut EconomicActivation,
) -> Option<Command> {
    use EconomicActivation::*;
    let mut inputs = None;
    loop {
        let index = match *step {
            Complete => return None,
            Allocate => {
                if v.player().cities.is_empty() {
                    *step = Complete;
                    return None;
                }
                // Control::Manager activates Economic before Military. An
                // upgrade consumes that single opportunity even on restore.
                budget.allocate(v.player().gold, v.has_great_people_available());
                budget.trade.observe(v);
                *step = Trade(0);
                continue;
            }
            Trade(mut cursor) => {
                if let Some(order) = budget.trade.dispatch(v, &mut cursor) {
                    *step = Trade(cursor);
                    return Some(Command::Unit(order));
                }
                *step = Upgrade;
                continue;
            }
            Upgrade => {
                *step = Focus(0);
                if let Some(order) = military::upgrade(v, budget, memory, prior_techs) {
                    return Some(Command::Unit(order));
                }
                continue;
            }
            Focus(i) | Review(i) | Fill(i) | Ordered(i) => i,
        };
        let Some(&city) = v.player().cities.get(index) else {
            *step = Complete;
            return None;
        };
        let (research, outputs) = inputs.get_or_insert_with(|| Research::forecasts(v));
        let Some(&forecast) = outputs
            .get(index)
            .filter(|f| f.city().id == city)
            .or_else(|| outputs.iter().find(|f| f.city().id == city))
        else {
            *step = Focus(index + 1);
            continue;
        };
        let c = forecast.city();
        if matches!(*step, Focus(_)) {
            // Reassignment can immediately reverse the surplus comparison.
            *step = Review(index);
            if let Some(focus) = growth(v, c, forecast.yields().food) {
                return Some(Command::City(CityOrder::SetCitizenFocus { city, focus }));
            }
        }
        // An emptied queue must be refilled. Never defensively cancel the
        // replacement, but keep testing purchases after a successful order.
        if c.queue.is_empty() && !matches!(*step, Ordered(_)) {
            *step = Fill(index);
        }
        let military = Military::assess(v, c, memory, prior_techs);
        let eval = Evaluation::new(
            v,
            forecast,
            outputs,
            *research,
            military,
            budget.trade.best(v),
        );
        if let Some(order) = city_order(v, c, *step, budget, eval, active) {
            if matches!(order, CityOrder::SetProduction { .. }) {
                *step = Ordered(index);
            }
            return Some(Command::City(order));
        }
        *step = Focus(index + 1);
    }
}

fn growth(v: &PlayerView<'_>, c: &City, food: i32) -> Option<CitizenFocus> {
    let (mut favored, mut disfavored) = c.citizen_focus.masks();
    let population = i32::from(c.population);
    let want = food - 200 * population < 100 && v.city_housing(c.id)? > population;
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
    step: EconomicActivation,
    budget: &mut Savings,
    eval: Evaluation<'_>,
    active: &mut Contracts,
) -> Option<CityOrder> {
    use ProductionItem::*;
    let city = c.id;
    let review_queue = matches!(step, EconomicActivation::Review(_));
    let idle = c.queue.is_empty() && !matches!(step, EconomicActivation::Ordered(_));
    let military = &eval.military;
    let mut worker = None;
    let mut defense = None;
    let mut selected = None;
    let mut unit_value = i32::MIN;
    let mut project_value = if military.defensive { 0 } else { i32::MIN };
    let mut best_building = None;

    for item in v.iter_city_construction(city) {
        match item {
            Unit(k) if k == v.stock_ids().builder => {
                if !military.defensive
                    && let Some(score) = active.builder_request(v, city)
                {
                    worker = Some((score, item));
                }
            }
            Unit(k) if v.rules().unit(k).flags.is_trader => {
                if idle
                    && !military.defensive
                    && let Some(score) = eval.unit(k)
                {
                    unit_value = unit_value.max(score);
                    select(
                        &mut selected,
                        score,
                        1,
                        u16::from(v.rules().unit(k).collection_index),
                        item,
                    );
                }
            }
            Unit(k) => {
                let def = v.rules().unit(k);
                if !def.is_combat() || def.build_charges {
                    continue;
                }
                if military.threat.is_some()
                    && let Some(key) = military.city_rank(v, city, def)
                    && defense.is_none_or(|(score, _)| key > score)
                {
                    defense = Some((key, item));
                }
                // MinorCivUnitBuilds gives Recon and Carrier zero production
                // preference. Emergency purchases use combat rankings instead.
                if matches!(
                    def.promotion_class,
                    UnitClass::Recon | UnitClass::NavalCarrier
                ) {
                    continue;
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
                // A busy queue can only buy a new building. Its existing
                // order is evaluated separately if defense requires a review.
                if !idle && (v.player().gold <= 0 || matches!(item, RepairBuilding(_))) {
                    continue;
                }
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
    if v.player().gold > 0 {
        if let Some((score, _, _, item)) = best_building
            && let Some(price) = v.gold_purchase_cost(city, item)
            && i64::from(score) >= price * 256 / 800
            && let Some(order) = buy(v, budget, city, item, false)
        {
            return Some(order);
        }
    }
    if !idle {
        if review_queue && military.defensive && must_clear(v, c, &eval, active) {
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
    if let Some((score, item)) = active.district_request(v, city, &eval)
        && contract.is_none_or(|(s, _)| score > s)
    {
        contract = Some((score, item));
    }
    if let Some((score, item)) = contract
        && contract_wins(score, unit_value, project_value)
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

fn contract_wins(score: i32, unit: i32, project: i32) -> bool {
    score >= unit.saturating_sub(256) && score >= project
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

use c6_core::{DistrictKind, TechKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct DistrictGoal {
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    value: i32,
    stage: Stage,
    waited: u8,
}
/// Contract Manager Decorator checks elapsed updates before incrementing.
/// Submission, completion and work in progress reset the timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Stage {
    Unlock,
    Clear(TechKind),
    Build,
}
impl Stage {
    fn limit(self) -> u8 {
        match self {
            Self::Unlock => 8,
            Self::Clear(_) => 10,
            Self::Build => 15,
        }
    }
}

impl DistrictGoal {
    fn item(self) -> ProductionItem {
        ProductionItem::District {
            kind: self.kind,
            plot: self.plot,
        }
    }

    fn stage(v: &PlayerView<'_>, kind: DistrictKind, plot: PlotId) -> Stage {
        let d = v.rules().district(kind);
        let p = v.player();
        if d.prereq_tech.is_some_and(|t| !p.has_tech(t))
            || d.prereq_civic.is_some_and(|c| !p.has_civic(c))
        {
            return Stage::Unlock;
        }
        // CheckPlot disallows automatic removal. AddGoalTech uses the
        // resource connector instead of the harvest operation's technology.
        let Some(m) = v.remembered_plot(plot) else {
            return Stage::Build;
        };
        if m.resource.is_some() {
            let res = v.rules().resource(m.resource);
            let connector = res.improvement_on(m.terrain);
            if let Some(t) = v
                .rules()
                .improvements
                .get(connector.index())
                .and_then(|i| i.prereq_tech)
                && !p.has_tech(t)
            {
                return Stage::Clear(t);
            }
            if !res.requires_feature_removal(m.terrain) {
                return Stage::Build;
            }
        }
        if !d.requires_forest
            && let Some((_, h)) = v
                .rules()
                .feature_removal
                .iter()
                .find(|(f, _)| *f == m.feature)
            && !p.has_tech(h.tech)
        {
            return Stage::Clear(h.tech);
        }
        // The district tree's Priority jumps directly to the build
        // request on a successful builder search. No mandatory chop.
        Stage::Build
    }

    fn active(self, v: &PlayerView<'_>) -> bool {
        v.production_cost(self.city, self.item()).is_some()
            || v.district_forecast_cost(self.city, self.kind, self.plot)
                .is_some()
    }
    fn refresh(&mut self, v: &PlayerView<'_>) -> bool {
        if !self.active(v) {
            return false;
        }
        let stage = Self::stage(v, self.kind, self.plot);
        let d = v.rules().district(self.kind);
        let p = v.player();
        let underway = match stage {
            Stage::Unlock => {
                d.prereq_tech.is_some() && d.prereq_tech == p.current_tech
                    || d.prereq_civic.is_some() && d.prereq_civic == p.current_civic
            }
            Stage::Clear(t) => Some(t) == p.current_tech,
            Stage::Build => v
                .own_city(self.city)
                .and_then(|c| c.active_order())
                .is_some_and(|order| order.item == self.item()),
        };
        self.advance(stage, underway)
    }
    fn advance(&mut self, stage: Stage, underway: bool) -> bool {
        if self.stage != stage || underway {
            self.stage = stage;
            self.waited = 0;
        } else if self.waited >= stage.limit() {
            return false;
        } else {
            self.waited += 1;
        }
        true
    }
}

impl Contracts {
    pub fn district_goals(&self, v: &PlayerView<'_>) -> Vec<(DistrictKind, PlotId, i32)> {
        self.districts
            .iter()
            .filter(|g| g.active(v))
            .map(|g| (g.kind, g.plot, g.value))
            .collect()
    }
    pub fn clearance_goals(&self, v: &PlayerView<'_>) -> impl Iterator<Item = (TechKind, i32)> {
        self.districts.iter().filter_map(move |g| match g.stage {
            Stage::Clear(t) if !v.player().has_tech(t) && g.active(v) => Some((t, g.value)),
            _ => None,
        })
    }
    fn district_request(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
        eval: &Evaluation<'_>,
    ) -> Option<(i32, ProductionItem)> {
        let goal = self
            .districts
            .iter_mut()
            .find(|g| g.city == city && g.stage == Stage::Build)?;
        if eval.military.defensive && !v.rules().district(goal.kind).defensible {
            return None;
        }
        v.production_cost(city, goal.item())?;
        // QueueNextBuild updates each validated contract before comparing
        // bids. Keep the highest value seen while this site stays reserved.
        let favored = v
            .player()
            .city_state
            .is_some_and(|k| specialty(k.category()) == v.rules().district(goal.kind).role);
        if let Some(now) = eval.district(goal.kind, goal.plot, goal.item(), favored) {
            goal.value = goal.value.max(now);
        }
        Some((goal.value, goal.item()))
    }
}

// GetBestDistrict considers bids above the old value. Only the winner
// attempts ReservePlot and has to beat the incumbent by over 20.
fn replaces(offer: i32, held: i32) -> bool {
    offer / 256 > held / 256 + 20
}
pub(super) fn plan(v: &PlayerView<'_>, active: &mut Contracts, rng: &mut Rng) {
    let mut expired = Vec::new();
    active.districts.retain_mut(|g| {
        if g.refresh(v) {
            true
        } else {
            expired.push(g.city);
            false
        }
    });
    let mut inputs = None;
    for (i, (city, _)) in v.owned_cities().enumerate() {
        let site = if let Some(g) = active.districts.iter().find(|g| g.city == city) {
            Some(g.plot)
        } else if !expired.contains(&city)
            && let Some(g) = {
                let (research, outputs) = inputs.get_or_insert_with(|| Research::forecasts(v));
                district(v, outputs, i, *research, active.reservation(v, city), rng)
            }
        {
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
    outputs: &[c6_view::ProductionForecast<'_>],
    index: usize,
    research: Research<'_>,
    worker: Option<(PlotId, i32)>,
    rng: &mut Rng,
) -> Option<DistrictGoal> {
    let forecast = outputs[index];
    let c = forecast.city();
    let eval = Evaluation::new(v, forecast, outputs, research, Military::default(), 0);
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
                    city: c.id,
                    kind,
                    plot,
                    value,
                    stage: DistrictGoal::stage(v, kind, plot),
                    waited: 0,
                });
            }
        }
    }
    best.filter(|g| worker.is_none_or(|(site, score)| site != g.plot || replaces(g.value, score)))
}

fn must_clear(v: &PlayerView<'_>, c: &City, eval: &Evaluation<'_>, active: &Contracts) -> bool {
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
                && g.stage == Stage::Build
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
    use super::*;
    #[test]
    fn district_claim_limits_reset_at_each_stage_and_while_underway() {
        let i = c6_rules::stock_rules().1;
        let mut goal = DistrictGoal {
            city: CityId::new(0),
            kind: i.campus,
            plot: PlotId::new(1),
            value: 1,
            stage: Stage::Unlock,
            waited: 0,
        };
        for (stage, limit) in [
            (Stage::Unlock, 8),
            (Stage::Clear(i.mining), 10),
            (Stage::Build, 15),
        ] {
            if goal.stage != stage {
                assert!(goal.advance(stage, false));
            }
            assert_eq!(goal.waited, 0);
            for _ in 0..limit {
                assert!(goal.advance(stage, false));
            }
            let mut expired = goal;
            assert!(!expired.advance(stage, false));
            assert!(goal.advance(stage, true));
            assert_eq!(goal.waited, 0);
            assert!(goal.advance(stage, false));
        }
    }

    #[test]
    fn managed_contract_may_trail_unit_by_one_whole_point_but_must_match_project() {
        let score = 37 * 256 + 7;
        assert!(super::contract_wins(score, score + 256, score));
        assert!(!super::contract_wins(score, score + 257, score));
        assert!(!super::contract_wins(score, score, score + 1));
        assert!(super::contract_wins(0, i32::MIN, i32::MIN));
    }

    #[test]
    fn district_worker_reservation_requires_more_than_twenty_whole_points() {
        assert!(!super::replaces(120 * 256 + 255, 100 * 256));
        assert!(super::replaces(121 * 256, 100 * 256 + 255));
    }
}
