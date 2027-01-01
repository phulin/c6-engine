//! Economic (priority 3) precedes CityBuild and Military (2). CityBuild
//! gets another visit in DoTurn, after priority 4 and 3 operation trees.
use super::*;
use crate::npc::{MinorSeat, tactics::Progress};
use c6_core::UnitId;
use c6_sim::state::income::TICK;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) enum EconomicActivation {
    #[default]
    Allocate,
    Contracts {
        need: i64,
        pending: Vec<Purchase>,
    },
    Balance(i64),
    Maintenance(i64),
    Trade(Vec<UnitId>),
    Cities {
        pending: Vec<(CityId, u32)>,
        stage: Stage,
    },
    Upgrade,
    Veterans,
    Defense,
    Patrol {
        naval: bool,
    },

    Emergency {
        pending: Vec<CityId>,
        ordered: bool,
    },
    CityEvents,
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) enum Stage {
    #[default]
    Focus,
    Review,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) enum Purchase {
    Reinforcement(Request),
    City(CityId),
    Worker(CityId, PlotId),
}

fn cities(v: &PlayerView<'_>) -> Vec<CityId> {
    let mut cities: Vec<_> = v.player().cities_in_slot_order().collect();
    cities.reverse();
    cities
}

impl Savings {
    pub(in crate::npc) fn observe_markets(&mut self, v: &PlayerView<'_>) {
        self.trade.observe(v);
    }

    pub(in crate::npc) fn best_trade(&self, v: &PlayerView<'_>) -> i32 {
        self.trade.best(v)
    }
}

impl MinorSeat {
    pub(in crate::npc) fn price_cities(&mut self, v: &PlayerView<'_>) {
        let (research, outputs) = Research::forecasts(v);
        let best = self.savings.best_trade(v);
        self.prices = outputs
            .iter()
            .map(|&forecast| {
                let mut military = Military::reviewed(
                    v,
                    forecast.city(),
                    &self.observations,
                    self.activation.efficiency_techs,
                    &self.reviews,
                );
                military.assigned(v, &self.standing, &self.operations);
                military.naval = self.preferences.naval;
                Evaluation::new(v, forecast, &outputs, research, military, best).off_turn(
                    &self.prices,
                    self.savings.gold_bonus,
                    &self.city_targets,
                )
            })
            .collect();
    }

    // Only accepted contracts from earlier tree updates reach Economic.
    // Operations.xml gives both assault trees priority 3. City requests
    // have priority 2 and retain submission order on a tie.
    pub(super) fn purchases(&self) -> Vec<Purchase> {
        let mut pending = Vec::new();
        for r in &self.development.receipts {
            if r.working.is_some() {
                continue;
            }
            pending.push(match r.source {
                Source::Assault(a) => Purchase::Reinforcement(a),
                Source::Order(id) => Purchase::City(id),
                Source::Worker(id, plot) => Purchase::Worker(id, plot),

                Source::District(_) => continue,
            });
        }
        pending.sort_by_key(|p| !matches!(p, Purchase::Reinforcement(_)));
        pending.reverse();
        pending
    }

    fn purchase(&mut self, v: &PlayerView<'_>, request: Purchase) -> Option<CityOrder> {
        let threatened = |city| {
            v.own_city(city)
                .is_some_and(|c| self.reviews.get(c).is_some_and(|r| r.priority().is_some()))
        };
        let active = &mut self.development;
        match request {
            Purchase::Reinforcement(r) => {
                if !active.assaults.contains(&r) || active.working(r.slot, r.kind) {
                    return None;
                }
                // Unrestricted purchase attempts every city. The economic
                // contract completes without a training subscription.
                for city in v.player().cities_in_slot_order() {
                    if let Some(cmd) = buy(
                        v,
                        &mut self.savings,
                        city,
                        ProductionItem::Unit(r.kind),
                        threatened(city),
                    ) {
                        active.retire(Source::Assault(r));
                        self.activation.defense.cancel_training(
                            &mut self.operations,
                            r.slot,
                            false,
                        );
                        return Some(cmd);
                    }
                }
                None
            }
            Purchase::Worker(city, plot) => {
                let source = Source::Worker(city, plot);
                if !active
                    .receipts
                    .iter()
                    .any(|r| r.source == source && r.working.is_none())
                {
                    return None;
                }
                let order = v.player().cities_in_slot_order().find_map(|origin| {
                    buy(
                        v,
                        &mut self.savings,
                        origin,
                        active.receipts.iter().find(|r| r.source == source)?.item,
                        threatened(origin),
                    )
                })?;
                active.retire(source);
                Some(order)
            }
            Purchase::City(city) => {
                let c = v.own_city(city)?;
                let (research, outputs) = Research::forecasts(v);
                let forecast = *outputs.iter().find(|f| f.city().id == city)?;
                let mut military = Military::reviewed(
                    v,
                    c,
                    &self.observations,
                    self.activation.efficiency_techs,
                    &self.reviews,
                );
                military.assigned(v, &self.standing, &self.operations);
                military.naval = self.preferences.naval;
                let eval = Evaluation::new(
                    v,
                    forecast,
                    &outputs,
                    research,
                    military,
                    self.savings.best_trade(v),
                )
                .priced(&self.prices);
                let order = active.purchase(
                    v,
                    city,
                    &mut self.savings,
                    &BuildingBids::new(&eval),
                    eval.military.threat.is_some(),
                )?;
                active.retire(Source::Order(city));
                Some(order)
            }
        }
    }

    pub(in crate::npc) fn queue_next_build(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
    ) -> Option<CityOrder> {
        let (research, outputs) = Research::forecasts(v);
        let forecast = *outputs.iter().find(|f| f.city().id == city)?;
        let c = forecast.city();
        let mut military = Military::reviewed(
            v,
            c,
            &self.observations,
            self.activation.efficiency_techs,
            &self.reviews,
        );
        military.assigned(v, &self.standing, &self.operations);
        military.naval = self.preferences.naval;
        let eval = Evaluation::new(
            v,
            forecast,
            &outputs,
            research,
            military,
            self.savings.best_trade(v),
        )
        .priced(&self.prices);
        city_order(v, c, &mut Stage::Review, eval, &mut self.development, None)
    }

    pub(in crate::npc) fn economy(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        scratch: &mut c6_sim::movement::SpatialScratch,
        targets: &mut crate::npc::tactics::Targets,
    ) -> Option<Command> {
        use EconomicActivation::*;
        let prior = self.activation.efficiency_techs;
        let mut inputs = None;
        let mut costs = None;
        'economy: loop {
            if let Some(order) = self.development.next_clear(v) {
                return Some(Command::City(order));
            }
            let Progress::Economy(step) = &mut self.activation.progress else {
                unreachable!()
            };
            let next = match step {
                Complete => return None,
                Allocate => {
                    self.savings.gold_bonus = gold_bonus(v);
                    let need = self.savings.allocate(
                        v.player().gold_precise() / TICK,
                        v.has_great_people_available(),
                    );
                    Contracts {
                        need,
                        pending: self.purchases(),
                    }
                }
                Contracts { need, pending } => {
                    if let Some(request) = pending.pop() {
                        if let Some(order) = self.purchase(v, request) {
                            return Some(Command::City(order));
                        }
                        continue;
                    }
                    *step = Balance(*need);
                    if v.owned_cities().any(|(_, city)| {
                        self.reviews.get(city).and_then(|r| r.priority()).is_some()
                    }) && let Some(order) = v.npc_defensive_bribe()
                    {
                        return Some(Command::Combat(order));
                    }
                    continue;
                }
                Balance(need) => {
                    // Use the balance after contracts and the single bribe attempt.
                    Maintenance(Savings::maintenance_needed(
                        *need,
                        v.player().gold_precise() / TICK,
                    ))
                }
                Maintenance(need) => {
                    if *need > 0
                        && let Some((order, saved)) = military::reduce_maintenance(v, |id| {
                            self.activation.defense.claimed(id)
                                || self.controllers.refit_owner(id).is_some()
                                || self
                                    .patrols
                                    .iter()
                                    .flatten()
                                    .any(|team| team.members.contains(&id))
                        })
                    {
                        *need -= saved;
                        return Some(Command::Unit(order));
                    }
                    Trade(trade::recruit(v, &self.activation.done))
                }
                Trade(units) => {
                    if let Some(order) =
                        self.savings
                            .trade
                            .dispatch(v, units, &mut self.activation.done)
                    {
                        return Some(Command::Unit(order));
                    }
                    // Homeland settles in DoTurn at priority 3, after all
                    // DoTurnActivate visits. A new CityBuild controller
                    // can queue a default at priority 2 (Emergency below),
                    // but its first growth and event checks wait a turn.
                    Cities {
                        pending: std::mem::take(&mut self.activation.city_activations),
                        stage: Stage::Focus,
                    }
                }
                Cities { pending, stage } => {
                    if let Some(&(city, generation)) = pending.last() {
                        if !v
                            .own_city(city)
                            .is_some_and(|c| c.ownership_generation == generation)
                        {
                            pending.pop();
                            *stage = Stage::Focus;
                            continue;
                        }
                        let (research, outputs) =
                            inputs.get_or_insert_with(|| Research::forecasts(v));
                        if let Some(&forecast) = outputs.iter().find(|f| f.city().id == city) {
                            let c = forecast.city();
                            let mut focus = None;
                            if *stage == Stage::Focus {
                                // CityBuild calculates once before CheckGrowth.
                                // A focus, queue or combat response may suspend
                                // this city without repeating its assessment.
                                let report =
                                    self.reviews
                                        .review(v, c, &self.observations, &self.operations);
                                self.controllers.check_threat(v, c, report.priority());
                                *stage = Stage::Review;
                                focus = growth(v, c, forecast.yields().food);
                            }
                            let mut military =
                                Military::reviewed(v, c, &self.observations, prior, &self.reviews);
                            military.assigned(v, &self.standing, &self.operations);
                            military.naval = self.preferences.naval;
                            let eval =
                                Evaluation::new(
                                    v,
                                    forecast,
                                    outputs,
                                    research.with_costs(costs.get_or_insert_with(|| {
                                        crate::npc::development::Costs::new(v)
                                    })),
                                    military,
                                    self.savings.best_trade(v),
                                )
                                .priced(&self.prices);
                            if let Some(command) = focus {
                                return Some(command);
                            }
                            let managed = self
                                .development
                                .receipts
                                .iter()
                                .find(|r| r.working == Some(city))
                                .map(|r| r.source);
                            let order = city_order(
                                v,
                                c,
                                stage,
                                eval,
                                &mut self.development,
                                Some((rng, &self.controllers)),
                            );
                            if !matches!(order, Some(CityOrder::CancelProduction { .. })) {
                                self.controllers
                                    .start_events(&self.development.events(v, city));
                            }
                            if let Some(order) = order {
                                if matches!(order, CityOrder::CancelProduction { .. })
                                    && let Some(Source::Assault(a)) = managed
                                    && a.airstrike.is_none()
                                {
                                    // UpdateWorkingContract cancels invalid work, allowing a
                                    // fresh request. Threat reprioritization fails the request
                                    // and RecruitUnits ends that operation.
                                    self.activation.defense.cancel_training(
                                        &mut self.operations,
                                        a.slot,
                                        *stage == Stage::Clear,
                                    );
                                }
                                if matches!(
                                    order,
                                    CityOrder::Produce {
                                        placement: c6_sim::state::QueuePlacement::Replace(0),
                                        ..
                                    }
                                ) {
                                    pending.pop();
                                    *stage = Stage::Focus;
                                }
                                return Some(Command::City(order));
                            }
                        }
                        pending.pop();
                        *stage = Stage::Focus;
                        continue;
                    }
                    Upgrade
                }
                Upgrade => {
                    *step = Veterans;
                    self.start_assault(v);
                    if let Some(order) =
                        military::upgrade(v, &mut self.savings, &self.observations, prior)
                    {
                        return Some(Command::Unit(order));
                    }
                    continue;
                }
                Veterans => {
                    // Military::DoTurn names combat veterans after upgrades.
                    // Stock level 3 is two earned promotions in the sim.
                    self.named_veterans.retain(|&id| v.own_unit(id).is_some());
                    for (id, u) in v.units_in_slot_order() {
                        let d = v.rules().unit(u.kind);
                        if u.level < 2 || !d.is_combat() || self.named_veterans.contains(&id) {
                            continue;
                        }
                        use c6_rules::{Domain, UnitClass::*};
                        let (prefix, suffix) = match (d.domain, d.promotion_class) {
                            (_, Monk) => (26, 26),
                            (_, GiantDeathRobot) => (15, 16),
                            (_, RockBand) => (118, 155),
                            (_, Nihang) => continue,
                            (Domain::Air, _) => (86, 19),
                            (Domain::Sea, _) => (86, 23),
                            (_, Recon) => (86, 18),
                            (_, Ranged | Siege) => (86, 17),
                            (_, LightCavalry | HeavyCavalry) => (86, 20),
                            _ => (86, 81),
                        };
                        rng.draw_index(prefix);
                        rng.draw_index(suffix);
                        self.named_veterans.push(id);
                    }
                    Defense
                }
                Defense => {
                    if let Some(cmd) = self
                        .defend(v, targets, scratch)
                        .or_else(|| self.attack_cities(v, targets, scratch))
                    {
                        return Some(cmd);
                    }
                    Patrol { naval: false }
                }
                Patrol { naval } => {
                    let sea = *naval;
                    if let Some(cmd) = self.patrol(v, targets, scratch, sea) {
                        return Some(cmd);
                    }
                    if !sea {
                        Patrol { naval: true }
                    } else {
                        Emergency {
                            pending: cities(v),
                            ordered: false,
                        }
                    }
                }
                Emergency { pending, ordered } => {
                    while let Some(&city) = pending.last() {
                        // QueueNextBuild runs once in each visit. A trigger
                        // may have emptied a front or submitted a new bid
                        // since activation, including an assault request.
                        if !*ordered && v.own_city(city).is_some_and(|c| c.queue.is_empty()) {
                            *ordered = true;
                            if let Some(order) = self.queue_next_build(v, city) {
                                return Some(Command::City(order));
                            }
                            continue 'economy;
                        }
                        if let Some(c) = v.own_city(city)
                            && let Some(order) = military::emergency(
                                v,
                                c,
                                &self.observations,
                                prior,
                                &self.reviews,
                                &mut self.savings,
                            )
                        {
                            return Some(Command::City(order));
                        }
                        pending.pop();
                        *ordered = false;
                    }
                    CityEvents
                }
                CityEvents => {
                    if let Some(cmd) = self.city_events(v) {
                        return Some(cmd);
                    }
                    Complete
                }
            };
            self.activation.progress = Progress::Economy(next);
        }
    }
}
