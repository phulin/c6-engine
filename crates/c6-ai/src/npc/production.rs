//! Minor city production, development and purchases via standard commands.
mod military;
mod training;
pub(super) use training::{Request, Training};
mod orders;
pub(super) use orders::OrderGoal;
use values::BuildingBids;
mod refit;
mod savings;
mod trade;
mod values;
use super::{Contracts, Sighting, development::Research, value};
use c6_core::{CityId, DistrictKind, PlotId, Rng, TechKind, UnitKind};
use c6_rules::{DistrictRole, MilitaryFormation, UnitClass};
use c6_sim::{CityOrder, Command};
use c6_state::{CitizenFocus, City, PlayerKind, ProductionItem};
use c6_view::PlayerView;
pub(super) use military::Military;
pub use savings::Savings;
pub(super) use values::Evaluation;

/// A seat resumes at its pending city after every returned command. The city
/// list is stable through production, including purchases and queue changes.
/// Keep balances in Savings and retire this cursor at activation reset.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum EconomicActivation {
    #[default]
    Allocate,
    Maintenance(i64),
    Trade(usize),
    Upgrade,
    Defense,
    Refit(refit::Pass),
    Focus(usize),
    Review(usize),
    Fill(usize),
    // CanTrain may allow a unit that OnNewFrontUnit discards. CityBuild
    // issues one idle order per city, even if the queue remains empty.
    Ordered(usize),
    Complete,
}

impl EconomicActivation {
    pub(super) fn after_defense(v: &PlayerView<'_>, budget: &mut Savings) -> Self {
        if budget.refits.triggered(v) {
            Self::Refit(Default::default())
        } else {
            Self::Focus(0)
        }
    }
}

pub(super) fn choose(
    v: &PlayerView<'_>,
    active: &mut Contracts,
    budget: &mut Savings,
    memory: &[Sighting],
    activation: &mut super::Activation,
    scratch: &mut c6_sim::movement::SpatialScratch,
    targets: &mut super::tactics::Targets,
) -> Option<Command> {
    use EconomicActivation::*;
    let super::tactics::Progress::Economy(step) = &mut activation.progress else {
        unreachable!()
    };
    let prior_techs = activation.efficiency_techs;
    let mut inputs = None;
    loop {
        let index = match *step {
            Complete | Defense => return None,
            Allocate => {
                if v.player().cities.is_empty() {
                    *step = Complete;
                    return None;
                }
                // Control::Manager activates Economic before Military. An
                // upgrade consumes that single opportunity even on restore.
                *step =
                    Maintenance(budget.allocate(v.player().gold, v.has_great_people_available()));
                continue;
            }
            Maintenance(need) => {
                if need > 0
                    && let Some((order, saved)) = military::reduce_maintenance(v)
                {
                    *step = Maintenance(need - saved);
                    return Some(Command::Unit(order));
                }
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
                *step = Defense;
                if let Some(order) = military::upgrade(v, budget, memory, prior_techs) {
                    return Some(Command::Unit(order));
                }
                continue;
            }
            Refit(ref mut pass) => {
                if let Some(cmd) = pass.choose(v, budget, &mut activation.done, scratch, targets) {
                    return Some(cmd);
                }
                *step = Focus(0);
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
        if let Some(order) = city_order(v, c, step, budget, eval, active) {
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
    step: &EconomicActivation,
    budget: &mut Savings,
    eval: Evaluation<'_>,
    active: &mut Contracts,
) -> Option<CityOrder> {
    use ProductionItem::*;
    let city = c.id;
    let review_queue = matches!(step, EconomicActivation::Review(_));
    let idle = c.queue.is_empty() && !matches!(step, EconomicActivation::Ordered(_));
    let military = &eval.military;
    let buildings = BuildingBids::new(&eval);
    let mut worker = None;
    let mut defense = None;
    let mut selected = None;
    let mut unit_value = i32::MIN;
    let mut project_value = if military.defensive { 0 } else { i32::MIN };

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
                if !idle {
                    continue;
                }
                let def = v.rules().building(k);
                if c.queue.iter().any(|q| q.item == item)
                    || (military.defensive && def.defense <= 0 && def.outer_defense_hp <= 0)
                {
                    continue;
                }
                if let Some(score) = buildings.score(k) {
                    select(&mut selected, score, 2, def.collection_index, item);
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
    if v.player().gold > 0
        && let Some(order) = active.purchase(v, city, budget, &buildings, military.threat.is_some())
    {
        return Some(order);
    }
    if !idle {
        if review_queue && military.defensive && must_clear(v, c, &eval, &buildings, active) {
            // RemoveAll is represented by canceling from the tail, so no
            // successor can become current between individual orders.
            active.training.retain(|t| t.city != city);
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
    // Managers submit in unit/building, district, improvement order.
    // Equal bids keep the first claim. A contract may trail a unit by
    // one point but must match a project.
    let mut contract = active.order_request(v, city, &eval, &buildings);
    let mut winner = None;
    for &request in &active.assaults {
        if !active.working(request.slot, request.kind)
            && let Some(score) = eval.assault_bid(request.kind, request.bid)
            && contract.is_none_or(|(s, _)| score > s)
        {
            contract = Some((score, Unit(request.kind)));
            winner = Some(request);
        }
    }
    for (score, item) in [active.district_request(v, city, &eval, &buildings), worker]
        .into_iter()
        .flatten()
    {
        if contract.is_none_or(|(s, _)| score > s) {
            winner = None;
            contract = Some((score, item));
        }
    }
    let mut item = if let Some((score, item)) = contract
        && contract_wins(score, unit_value, project_value)
    {
        if let Some(request) = winner {
            active.start_training(v, city, request, score);
        } else {
            active.started(city, item);
        }
        item
    } else {
        selected?.3
    };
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

// MinorCivDistricts excludes the other specialty choices from planning.
// The category override raises just one district's present value by 50%.
// Harbor and Neighborhood retain neutral preference.
#[derive(Clone, Copy)]
struct DistrictScoring<'a> {
    buildings: &'a BuildingBids,
    favored: Option<DistrictKind>,
    open_slot: bool,
}

impl<'a> DistrictScoring<'a> {
    fn new(
        forecast: c6_view::ProductionForecast<'_>,
        v: &PlayerView<'_>,
        buildings: &'a BuildingBids,
    ) -> Self {
        Self {
            buildings,
            favored: v
                .player()
                .city_state
                .map(|k| v.stock_ids().city_state_district(k.category())),
            open_slot: forecast.district_capacity().available() > 0,
        }
    }

    fn considers(self, d: &c6_rules::DistrictDef) -> bool {
        Some(d.kind) == self.favored
            || !d.unique
                && matches!(
                    d.role,
                    DistrictRole::Center | DistrictRole::Harbor | DistrictRole::Neighborhood
                )
    }
}

// Pillaged districts compete for the same site reservation as new builds.
// Derive the repair ID from the current city after capture or restoration.
fn district_item(
    site: Option<&c6_state::District>,
    kind: DistrictKind,
    plot: PlotId,
) -> ProductionItem {
    if let Some(d) = site.filter(|d| d.kind == kind && d.pillaged) {
        return ProductionItem::RepairDistrict(d.id);
    }
    ProductionItem::District { kind, plot }
}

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
    fn item(self, v: &PlayerView<'_>) -> ProductionItem {
        district_item(v.own_district_at(self.plot), self.kind, self.plot)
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
        v.production_cost(self.city, self.item(v)).is_some()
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
                .is_some_and(|order| order.item == self.item(v)),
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
        buildings: &BuildingBids,
    ) -> Option<(i32, ProductionItem)> {
        let goal = self
            .districts
            .iter_mut()
            .find(|g| g.city == city && g.stage == Stage::Build)?;
        if eval.military.defensive && !v.rules().district(goal.kind).defensible {
            return None;
        }
        let item = goal.item(v);
        v.production_cost(city, item)?;
        // QueueNextBuild updates each validated contract before comparing
        // bids. Keep the highest value seen while this site stays reserved.
        let scoring = DistrictScoring::new(eval.forecast, v, buildings);
        if let Some(now) = eval.district(goal.kind, goal.plot, item, scoring) {
            goal.value = goal.value.max(now);
        }
        Some((goal.value, item))
    }
}

// GetBestDistrict considers bids above the old value. Only the winner
// attempts ReservePlot and has to beat the incumbent by over 20.
fn replaces(offer: i32, held: i32) -> bool {
    offer / 256 > held / 256 + 20
}
pub(super) fn plan(
    v: &PlayerView<'_>,
    active: &mut Contracts,
    memory: &[Sighting],
    prior: c6_core::BitMask128,
    rng: &mut Rng,
) {
    let mut expired = Vec::new();
    active.districts.retain_mut(|g| {
        if g.refresh(v) {
            true
        } else {
            expired.push(g.city);
            false
        }
    });
    let (research, outputs) = Research::forecasts(v);
    let costs = super::development::Costs::new(v);
    let research = research.with_costs(&costs);
    active.orders.retain(|g| v.own_city(g.city).is_some());
    for &forecast in &outputs {
        let c = forecast.city();
        let city = c.id;
        let military = Military::assess(v, c, memory, prior);
        let eval = Evaluation::new(v, forecast, &outputs, research, military, 0);
        let buildings = BuildingBids::new(&eval);
        active.plan_order(v, c, &eval, &buildings);
        let site = if let Some(g) = active.districts.iter().find(|g| g.city == city) {
            Some(g.plot)
        } else if !expired.contains(&city)
            && let Some(g) = district(v, c, &eval, &buildings, active.reservation(v, city), rng)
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
    c: &City,
    eval: &Evaluation<'_>,
    buildings: &BuildingBids,
    worker: Option<(PlotId, i32)>,
    rng: &mut Rng,
) -> Option<DistrictGoal> {
    let scoring = DistrictScoring::new(eval.forecast, v, buildings);
    let mut candidates: Vec<_> = v
        .rules()
        .districts
        .iter()
        .filter(|d| scoring.considers(d))
        .collect();
    candidates.sort_unstable_by_key(|d| d.collection_index);
    let mut best: Option<DistrictGoal> = None;
    for plot in v.city_radius(c.id).filter(|p| c.territory.contains(p)) {
        let site = v.own_district_at(plot);
        if site.is_some_and(|d| d.completed && !d.pillaged) {
            continue;
        }
        for d in &candidates {
            let kind = d.kind;
            if site.is_some_and(|placed| placed.kind != kind)
                || d.role == DistrictRole::Center && plot != c.plot
            {
                continue;
            }
            let item = district_item(site, kind, plot);
            if let Some(value) = eval.district(kind, plot, item, scoring)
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

fn must_clear(
    v: &PlayerView<'_>,
    c: &City,
    eval: &Evaluation<'_>,
    buildings: &BuildingBids,
    active: &Contracts,
) -> bool {
    use ProductionItem::*;
    let Some(order) = c.active_order() else {
        return false;
    };
    let now = match order.item {
        Unit(k) | Formation { kind: k, .. } => {
            let u = v.rules().unit(k);
            if let Some(work) = active
                .training
                .iter()
                .find(|t| t.city == c.id && t.request.kind == k)
            {
                if u.melee == 0 || u.bombard > 0 || u.promotion_class == UnitClass::Recon {
                    return true;
                }
                Some(work.value.max(eval.unit(k).unwrap_or(0)))
            } else {
                // An ordinary military build without a managed contract is retained.
                return !u.is_combat() && (u.melee == 0 || u.bombard > 0);
            }
        }
        Building(k) | RepairBuilding(k) => {
            if v.rules().building(k).defense == 0 {
                return true;
            }
            buildings.score(k)
        }
        District { kind, plot } => {
            if !v.rules().district(kind).defensible {
                return true;
            }
            eval.district(
                kind,
                plot,
                order.item,
                DistrictScoring::new(eval.forecast, v, buildings),
            )
        }
        RepairDistrict(id) => {
            let Some(d) = v.own_district(id) else {
                return true;
            };
            if !v.rules().district(d.kind).defensible {
                return true;
            }
            eval.district(
                d.kind,
                d.plot,
                order.item,
                DistrictScoring::new(eval.forecast, v, buildings),
            )
        }
        Project(_) => return true,
        Wonder { .. } => return false,
    }
    .unwrap_or(0)
    .max(0);
    let required = now + now.max(80 * 256);
    active.assaults.iter().any(|r| {
        !active.working(r.slot, r.kind)
            && r.bid >= required
            && eval.assault_bid(r.kind, r.bid).is_some()
    }) || active
        .builder_request(v, c.id)
        .is_some_and(|score| score >= required)
        || active.districts.iter().any(|g| {
            let item = g.item(v);
            g.city == c.id
                && g.stage == Stage::Build
                && item != order.item
                && g.value >= required
                && v.production_cost(c.id, item).is_some()
        })
        || v.iter_city_construction(c.id).any(|item| match item {
            Building(k) if item != order.item => {
                buildings.score(k).is_some_and(|score| score >= required)
            }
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
