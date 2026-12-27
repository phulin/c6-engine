//! Economic (priority 3) precedes CityBuild and Military (2). CityBuild
//! gets another visit in DoTurn, after priority 4 and 3 operation trees.
use super::*;
use crate::npc::{MinorSeat, tactics::Progress};
use c6_core::UnitId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) enum EconomicActivation {
    #[default]
    Allocate,
    Contracts {
        need: i64,
        pending: Vec<Purchase>,
    },
    Maintenance(i64),
    Trade(Vec<UnitId>),
    Cities {
        pending: Vec<CityId>,
        stage: Stage,
    },
    Upgrade,
    Defense,
    Emergency {
        pending: Vec<CityId>,
        ordered: bool,
    },
    Refit(refit::Pass),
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
    Worker(CityId),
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
    // Only accepted contracts from earlier tree updates reach Economic.
    // Operations.xml gives both assault trees priority 3. City requests
    // have priority 2 and retain submission order on a tie.
    fn purchases(&self, v: &PlayerView<'_>) -> Vec<Purchase> {
        let mut pending = Vec::new();
        for &r in &self.development.assaults {
            if !self.development.working(r.slot, r.kind) {
                pending.push(Purchase::Reinforcement(r));
            }
        }
        for city in v.player().cities_in_slot_order() {
            if self.development.accepted(city) {
                pending.push(Purchase::City(city));
            }
            if self.development.builder_request(v, city).is_some() {
                pending.push(Purchase::Worker(city));
            }
        }
        pending.reverse();
        pending
    }

    fn purchase(&mut self, v: &PlayerView<'_>, request: Purchase) -> Option<CityOrder> {
        let threatened = |city| {
            v.own_city(city).is_some_and(|c| {
                crate::npc::homeland::assess(v, c, &self.observations)
                    .priority()
                    .is_some()
            })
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
                        active.assaults.retain(|a| a.slot != r.slot);
                        for op in &mut self.operations {
                            if let crate::npc::NpcOperation::Assault(f) = op
                                && f.slot == r.slot
                            {
                                f.request = None;
                            }
                        }
                        return Some(cmd);
                    }
                }
                None
            }
            Purchase::Worker(city) => {
                active.builder_request(v, city)?;
                v.player().cities_in_slot_order().find_map(|origin| {
                    buy(
                        v,
                        &mut self.savings,
                        origin,
                        ProductionItem::Unit(v.stock_ids().builder),
                        threatened(origin),
                    )
                })
            }
            Purchase::City(city) => {
                let c = v.own_city(city)?;
                let (research, outputs) = Research::forecasts(v);
                let forecast = *outputs.iter().find(|f| f.city().id == city)?;
                let military =
                    Military::assess(v, c, &self.observations, self.activation.efficiency_techs);
                let eval = Evaluation::new(
                    v,
                    forecast,
                    &outputs,
                    research,
                    military,
                    self.savings.best_trade(v),
                );
                active.purchase(
                    v,
                    city,
                    &mut self.savings,
                    &BuildingBids::new(&eval),
                    eval.military.threat.is_some(),
                )
            }
        }
    }

    pub(in crate::npc) fn economy(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut c6_sim::movement::SpatialScratch,
        targets: &mut crate::npc::tactics::Targets,
    ) -> Option<Command> {
        use EconomicActivation::*;
        let prior = self.activation.efficiency_techs;
        let mut inputs = None;
        loop {
            let Progress::Economy(step) = &mut self.activation.progress else {
                unreachable!()
            };
            let next = match step {
                Complete => return None,
                Allocate => {
                    let need = self
                        .savings
                        .allocate(v.player().gold, v.has_great_people_available());
                    Contracts {
                        need,
                        pending: self.purchases(v),
                    }
                }
                Contracts { need, pending } => {
                    if let Some(request) = pending.pop() {
                        if let Some(order) = self.purchase(v, request) {
                            return Some(Command::City(order));
                        }
                        continue;
                    }
                    Maintenance(*need)
                }
                Maintenance(need) => {
                    if *need > 0
                        && let Some((order, saved)) = military::reduce_maintenance(v, |id| {
                            self.activation.defense.claimed(id)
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
                    Cities {
                        pending: cities(v),
                        stage: Stage::Focus,
                    }
                }
                Cities { pending, stage } => {
                    if let Some(&city) = pending.last() {
                        let (research, outputs) =
                            inputs.get_or_insert_with(|| Research::forecasts(v));
                        if let Some(&forecast) = outputs.iter().find(|f| f.city().id == city) {
                            let c = forecast.city();
                            if *stage == Stage::Focus {
                                *stage = Stage::Review;
                                if let Some(focus) = growth(v, c, forecast.yields().food) {
                                    return Some(Command::City(CityOrder::SetCitizenFocus {
                                        city,
                                        focus,
                                    }));
                                }
                            }
                            let military = Military::assess(v, c, &self.observations, prior);
                            let eval = Evaluation::new(
                                v,
                                forecast,
                                outputs,
                                *research,
                                military,
                                self.savings.best_trade(v),
                            );
                            if let Some(order) =
                                city_order(v, c, stage, eval, &mut self.development)
                            {
                                if matches!(order, CityOrder::SetProduction { .. }) {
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
                    *step = Defense;
                    if let Some(order) =
                        military::upgrade(v, &mut self.savings, &self.observations, prior)
                    {
                        return Some(Command::Unit(order));
                    }
                    continue;
                }
                Defense => {
                    if let Some(cmd) = self
                        .defend(v, targets, scratch)
                        .or_else(|| self.attack_cities(v, targets, scratch))
                    {
                        return Some(cmd);
                    }
                    Emergency {
                        pending: cities(v),
                        ordered: false,
                    }
                }
                Emergency { pending, ordered } => {
                    while let Some(&city) = pending.last() {
                        // QueueNextBuild runs once in each visit. A trigger
                        // may have emptied a front or submitted a new bid
                        // since activation, including an assault request.
                        if !*ordered && v.own_city(city).is_some_and(|c| c.queue.is_empty()) {
                            *ordered = true;
                            let (research, outputs) = Research::forecasts(v);
                            if let Some(&forecast) = outputs.iter().find(|f| f.city().id == city) {
                                let c = forecast.city();
                                let military = Military::assess(v, c, &self.observations, prior);
                                let eval = Evaluation::new(
                                    v,
                                    forecast,
                                    &outputs,
                                    research,
                                    military,
                                    self.savings.best_trade(v),
                                );
                                if let Some(order) = city_order(
                                    v,
                                    c,
                                    &mut Stage::Review,
                                    eval,
                                    &mut self.development,
                                ) {
                                    return Some(Command::City(order));
                                }
                            }
                        }
                        if let Some(c) = v.own_city(city)
                            && let Some(order) = military::emergency(
                                v,
                                c,
                                &self.observations,
                                prior,
                                &mut self.savings,
                            )
                        {
                            return Some(Command::City(order));
                        }
                        pending.pop();
                        *ordered = false;
                    }
                    // City trees submit their new claims after the city
                    // manager. Do not spend on them in this activation.
                    plan(
                        v,
                        &mut self.development,
                        &self.observations,
                        prior,
                        self.savings.best_trade(v),
                        rng,
                    );
                    if self.savings.refits.triggered(v) {
                        Refit(Default::default())
                    } else {
                        Complete
                    }
                }
                Refit(pass) => {
                    if let Some(cmd) = pass.choose(
                        v,
                        &mut self.savings,
                        &mut self.activation.done,
                        scratch,
                        targets,
                    ) {
                        return Some(cmd);
                    }
                    Complete
                }
            };
            self.activation.progress = Progress::Economy(next);
        }
    }
}
