//! Minor city production, development and purchases via standard commands.
mod military;
mod training;
use training::Source;
pub(super) use training::{Receipt, Request};
mod orders;
pub(super) use orders::OrderGoal;
use values::BuildingBids;
mod refit;
pub(super) use refit::Pass as RefitPass;
mod savings;
mod trade;

mod values;
use super::{Contracts, Sighting, development::Research, value};
use c6_core::{CityId, DistrictKind, PlotId, TechKind, UnitKind};
use c6_rules::{DistrictRole, MilitaryFormation, UnitClass};
use c6_sim::state::{City, FocusDirective, FocusYield, PlayerKind, ProductionItem};
use c6_sim::{CityOrder, Command};
use c6_view::PlayerView;
pub(super) use military::Military;
pub use savings::Savings;
pub(super) use values::{CityBids, Evaluation};

// Economic::YieldBonus constructs -0.2 with floor, i.e. -52 Q8.
pub(super) fn gold_bonus(v: &PlayerView<'_>) -> i64 {
    if v.player().kind != c6_sim::state::PlayerKind::CityState {
        return 0;
    }
    let income = v.player().treasury_income.net / c6_sim::state::income::TICK;
    ((income.min(0) * -52) >> 8).min(9 * 256)
}

mod activation;
pub(super) use activation::EconomicActivation;

fn growth(v: &PlayerView<'_>, c: &City, food: i32) -> Option<Command> {
    let population = i32::from(c.population);
    let enabled = food - 200 * population < 100 && v.city_housing(c.id)? > population;
    let directive = FocusDirective::Favor(FocusYield::Food);
    (c.citizen_focus.contains(directive) != enabled).then_some(Command::City(
        CityOrder::SetCitizenFocus {
            city: c.id,
            directive,
            enabled,
        },
    ))
}

fn buy(
    v: &PlayerView<'_>,
    budget: &mut Savings,
    city: CityId,
    item: ProductionItem,
    emergency: bool,
) -> Option<CityOrder> {
    let price = v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)?;
    (price <= v.player().gold && budget.spend(price, emergency)).then_some(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Gold,
        city,
        item,
    })
}

fn city_order(
    v: &PlayerView<'_>,
    c: &City,
    step: &mut activation::Stage,
    eval: Evaluation<'_>,
    active: &mut Contracts,
    trigger: Option<(&mut c6_sim::DecisionDraws, &super::homeland::Controllers)>,
) -> Option<CityOrder> {
    use ProductionItem::*;
    let city = c.id;
    let military = &eval.military;
    let buildings = BuildingBids::new(&eval);
    if !c.queue.is_empty() {
        if *step != activation::Stage::Clear && active.review_work(v, c, &eval, &buildings) {
            return Some(CityOrder::CancelProduction { city, index: 0 });
        }
        // RemoveAll is one decision. A reaction between cancellations
        // cannot switch targets or turn the tail into the active order.
        if *step == activation::Stage::Clear
            || (military.defensive && must_clear(v, c, &eval, &buildings, active))
        {
            *step = activation::Stage::Clear;
            if let Some(r) = active.receipts.iter().find(|r| r.working == Some(city)) {
                active.retire(r.source)
            }
            return Some(CityOrder::CancelProduction {
                city,
                index: c.queue.len() - 1,
            });
        }
    }
    if let Some((rng, controllers)) = trigger {
        // CheckForUnitOrBuilding, CheckForDistrict and CheckForImprovement
        // take the trigger values before QueueNextBuild sets the default.
        active.plan_city(v, c, &eval, &buildings, rng, controllers);
    }
    if !c.queue.is_empty() {
        return None;
    }

    let mut selected = None;
    let mut unit_value = i32::MIN;
    let mut project_value = if military.defensive { 0 } else { i32::MIN };

    for item in v.iter_city_construction(city) {
        match item {
            Unit(k) if k == UnitKind::Builder => continue,
            Unit(k) if v.rules().unit(k).flags.is_trader => {
                if !military.defensive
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
                if def.flags.can_found_city
                    || def.build_charges
                    || military.defensive
                        && (def.melee == 0
                            || matches!(
                                def.promotion_class,
                                UnitClass::Recon | UnitClass::Civilian | UnitClass::Support
                            ))
                {
                    continue;
                }
                if let Some(score) = eval.unit(k) {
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
                if let Some(score) = buildings.score(k) {
                    select(&mut selected, score, 2, def.collection_index, item);
                }
            }
            _ => {}
        }
    }
    if !military.defensive {
        for item in v.project_bids(city) {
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
    let contract = active.choose_contract(v, c, &eval, &buildings);
    let (value, mut item) = if let Some((index, score, item)) = contract
        && contract_wins(score, unit_value, project_value)
    {
        active.begin(v, city, index);
        (score, item)
    } else {
        let (score, _, _, item) = selected?;
        if military.defensive && score < 0 {
            return None;
        }
        (score, item)
    };
    if matches!(item, Project(_)) && v.production_cost(city, item).is_none() {
        return None;
    }
    active.remember_build(city, value);
    if let Unit(kind) = item {
        for rank in [MilitaryFormation::Army, MilitaryFormation::Corps] {
            if v.production_cost(city, Formation { kind, rank }).is_some() {
                item = Formation { kind, rank };
                break;
            }
        }
    }
    Some(CityOrder::Produce {
        placement: c6_sim::state::QueuePlacement::Replace(0),
        city,
        item,
    })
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
            favored: v.player().city_state.map(|k| k.category().district()),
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
    site: Option<c6_sim::state::District>,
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
    reservation: Reservation,
    stage: Stage,
    waited: u8,
}
// Both triggers choose locations before either tree runs Reserve Plot.
// Losing a reservation after a successful claim leaves the tree running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Reservation {
    Pending,
    Held,
    Displaced,
}

/// Contract Manager Decorator checks elapsed updates before incrementing.
/// Submission, completion and work in progress reset the timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Stage {
    Unlock,
    Clear(TechKind),
    Purchase,
    Build,
}
impl Stage {
    fn limit(self) -> u8 {
        match self {
            Self::Unlock => 8,
            Self::Clear(_) | Self::Purchase => 10,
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
        if m.owner().is_none() {
            return Stage::Purchase;
        }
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
            Stage::Purchase => false,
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
    pub(in crate::npc) fn review_cities(&mut self, v: &PlayerView<'_>) {
        self.build_values
            .retain(|&(city, _)| v.own_city(city).is_some());
        self.clear.retain(|(city, _)| v.own_city(*city).is_some());
        self.orders.retain(|g| v.own_city(g.city).is_some());
        self.districts.retain(|g| v.own_city(g.city).is_some());
    }

    pub fn district_goals(&self, v: &PlayerView<'_>) -> Vec<(DistrictKind, PlotId, i32)> {
        self.districts
            .iter()
            .filter(|g| g.active(v))
            .map(|g| (g.kind, g.plot, g.value))
            .collect()
    }
    pub fn clearance_goals(&self, v: &PlayerView<'_>) -> impl Iterator<Item = (TechKind, i32)> {
        self.districts
            .iter()
            .filter_map(move |g| match g.stage {
                Stage::Clear(t) if !v.player().has_tech(t) && g.active(v) => Some((t, g.value)),
                _ => None,
            })
            .chain(self.workers.iter().filter_map(move |g| g.clearance_goal(v)))
    }
    fn district_request(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
        eval: &Evaluation<'_>,
        buildings: &BuildingBids,
    ) -> Option<(i32, ProductionItem)> {
        let reserved = self.reservation(v, city);
        let goal = self
            .districts
            .iter_mut()
            .find(|g| g.city == city && g.stage == Stage::Build)?;
        if eval.military.defensive && !v.rules().district(goal.kind).defensible {
            return None;
        }
        if goal.reservation == Reservation::Displaced {
            let scoring = DistrictScoring::new(eval.forecast, v, buildings);
            let mut best = None;
            for plot in v
                .city_radius(city)
                .filter(|&p| reserved.is_none_or(|(at, _)| at != p))
            {
                let item = district_item(v.own_district_at(plot), goal.kind, plot);
                if v.production_cost(city, item).is_some()
                    && let Some(value) = eval.district(goal.kind, plot, item, scoring)
                    && best.is_none_or(|(old, _)| value > old)
                {
                    best = Some((value, plot));
                }
            }
            goal.plot = best?.1;
            goal.reservation = Reservation::Held;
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Event {
    Attack(CityId, u32),
    Order(CityId),
    District(CityId),
    Worker(CityId),
}

impl Event {
    pub(in crate::npc) fn city(self) -> CityId {
        match self {
            Self::Attack(id, _) | Self::Order(id) | Self::Worker(id) | Self::District(id) => id,
        }
    }
}

impl Contracts {
    pub(in crate::npc) fn events(&self, v: &PlayerView<'_>, city: CityId) -> Vec<Event> {
        let mut active = Vec::new();
        if self.orders.iter().any(|g| g.city == city) {
            active.push(Event::Order(city));
        }
        if self.districts.iter().any(|g| g.city == city) {
            active.push(Event::District(city));
        }
        if self.reservation(v, city).is_some() {
            active.push(Event::Worker(city));
        }
        active
    }

    pub(in crate::npc) fn lose_city(&mut self, city: CityId) {
        self.build_values.retain(|&(id, _)| id != city);
        self.clear.retain(|(id, _)| *id != city);
        self.orders.retain(|g| g.city != city);
        self.districts.retain(|g| g.city != city);
        self.workers.retain(|g| g.city != city);
        self.receipts.retain_mut(|r| {
            r.cities.retain(|&id| id != city);
            !matches!(r.source, Source::Order(id) | Source::Worker(id, _) | Source::District(id) if id == city)
        });
    }

    fn plan_city(
        &mut self,
        v: &PlayerView<'_>,
        c: &City,
        eval: &Evaluation<'_>,
        buildings: &BuildingBids,
        rng: &mut c6_sim::DecisionDraws,
        controllers: &super::homeland::Controllers,
    ) {
        let city = c.id;
        // A training or purchase completion can retire the contract
        // before activation. The one-use tree still occupies its handle
        // until the manager updates it at priority two.
        let running = |event| controllers.event_order().any(|e| e == event);
        let mut expired = running(Event::District(city));
        self.districts.retain_mut(|g| {
            if g.city == city && !g.refresh(v) {
                expired = true;
                false
            } else {
                true
            }
        });
        if !running(Event::Order(city)) || self.orders.iter().any(|g| g.city == city) {
            self.plan_order(v, c, eval, buildings);
        }
        let mut excluded = self
            .districts
            .iter()
            .find(|g| g.city == city)
            .and_then(|g| (g.reservation == Reservation::Held).then_some(g.plot));
        if !expired && !self.districts.iter().any(|g| g.city == city) {
            let worker = self.reservation(v, city);
            if let Some(g) = district(v, c, eval, buildings, worker, rng) {
                // An earlier worker reservation already competed in GetBestDistrict.
                if worker.is_some_and(|(plot, _)| plot == g.plot) {
                    excluded = Some(g.plot);
                }
                self.districts.push(g);
            }
        }
        self.reserve_worker(
            v,
            &eval.military,
            city,
            excluded,
            !running(Event::Worker(city)),
        );
    }
}

fn district(
    v: &PlayerView<'_>,
    c: &City,
    eval: &Evaluation<'_>,
    buildings: &BuildingBids,
    worker: Option<(PlotId, i32)>,
    rng: &mut c6_sim::DecisionDraws,
) -> Option<DistrictGoal> {
    let mut best: Option<DistrictGoal> = None;
    district_bids(v, c, eval, buildings, |kind, plot, value| {
        if worker.is_none_or(|(site, score)| site != plot || value > score / 256 * 256)
            && best.is_none_or(|old| value > old.value || value == old.value && rng.below(2) != 0)
        {
            best = Some(DistrictGoal {
                city: c.id,
                kind,
                plot,
                value,
                reservation: Reservation::Pending,
                stage: DistrictGoal::stage(v, kind, plot),
                waited: 0,
            });
        }
    });
    best.filter(|g| worker.is_none_or(|(site, score)| site != g.plot || replaces(g.value, score)))
}

fn district_bids(
    v: &PlayerView<'_>,
    c: &City,
    eval: &Evaluation<'_>,
    buildings: &BuildingBids,
    mut accept: impl FnMut(DistrictKind, PlotId, i32),
) {
    let scoring = DistrictScoring::new(eval.forecast, v, buildings);
    let mut candidates: Vec<_> = v
        .rules()
        .available_districts()
        .filter(|d| scoring.considers(d))
        .collect();
    candidates.sort_unstable_by_key(|d| d.collection_index);

    for plot in v
        .city_radius(c.id)
        .filter(|&p| c.territory.contains(&p) || v.district_expansion_site(p))
    {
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
            if let Some(value) = eval.district(kind, plot, item, scoring) {
                accept(kind, plot, value)
            }
        }
    }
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
            if let Some(work) = active.receipts.iter().find(|r| r.working == Some(c.id)) {
                if u.melee == 0 || u.bombard > 0 || u.promotion_class == UnitClass::Recon {
                    return true;
                }
                Some(work.value.max(eval.unit(k).unwrap_or(0)))
            } else {
                if u.domain == c6_rules::Domain::Land && u.is_combat() && !u.flags.explorer {
                    return false;
                }
                if u.melee == 0 || u.bombard > 0 || u.promotion_class == UnitClass::Recon {
                    return true;
                }
                eval.unit(k)
            }
        }
        Building(k) | RepairBuilding(k) => {
            if v.rules().building(k).defense == 0 || v.rules().building(k).outer_defense_hp > 0 {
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
    .max(0)
    .max(
        active
            .receipts
            .iter()
            .find(|r| r.working == Some(c.id))
            .map_or(0, |r| r.value),
    );
    let required = now.saturating_add(now.max(80 * 256));
    active
        .receipts
        .iter()
        .any(|r| r.working.is_none() && r.cities.contains(&c.id) && r.value >= required)
        || v.iter_city_construction(c.id).any(|item| match item {
            Building(k) if item != order.item => {
                buildings.score(k).is_some_and(|score| score >= required)
            }
            Unit(k) => {
                let d = v.rules().unit(k);
                d.melee > 0
                    && !d.build_charges
                    && d.promotion_class != UnitClass::Recon
                    && eval.unit(k).is_some_and(|score| score > required)
            }
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn district_claim_limits_reset_at_each_stage_and_while_underway() {
        let mut goal = DistrictGoal {
            city: CityId::new(0),
            kind: DistrictKind::Campus,
            plot: PlotId::new(1),
            value: 1,
            reservation: Reservation::Held,
            stage: Stage::Unlock,
            waited: 0,
        };
        for (stage, limit) in [
            (Stage::Unlock, 8),
            (Stage::Clear(TechKind::Mining), 10),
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
