//! Convert recorded working deals to ordinary proposal and reply commands.
use super::{Check, Command, Game, PlayerId, Value, num, seat};
use c6_sim::diplomacy::deals::{DURATION, Order};
use c6_sim::state::diplomacy::{Exchange, Terms};

fn amount<T: TryFrom<u64>>(item: &Value) -> Check<T> {
    item["amount"]
        .as_u64()
        .filter(|&v| v > 0)
        .and_then(|v| T::try_from(v).ok())
        .ok_or_else(|| format!("invalid amount {item}"))
}

impl Game {
    pub(super) fn deal(&mut self, actor: PlayerId, a: &Value) -> Check<()> {
        let terms = self.deal_terms(a)?;
        let target = seat(num(&a["target"]));
        self.issue(actor, Command::Deal(Order::Offer { to: target, terms }))?;
        self.issue(target, Command::Deal(Order::Accept { from: actor }))
    }

    fn deal_terms(&self, a: &Value) -> Check<Terms> {
        let items = a["items"]
            .as_array()
            .ok_or("missing working deal, index a recording containing deals.jsonl with game.py")?;
        if let Some(effect) = a["effects"].as_array().and_then(|effects| effects.first()) {
            return Err(format!("unsupported deal effect {effect}"));
        }
        let mut terms = Terms::default();
        for item in items {
            let give = if item["from"] == a["owner"] && item["to"] == a["target"] {
                true
            } else if item["from"] == a["target"] && item["to"] == a["owner"] {
                false
            } else {
                return Err(format!("unexpected deal participants {item}"));
            };
            let payment = if give {
                &mut terms.give
            } else {
                &mut terms.request
            };
            let exchange = match (item["type"].as_str(), item["subtype"].as_str()) {
                (Some("c03f9783"), Some("00000000")) => {
                    use c6_rules::ResourceClass;
                    let class = match item["duration"].as_u64() {
                        Some(0) => ResourceClass::Strategic,
                        Some(n) if n == u64::from(DURATION) => ResourceClass::Luxury,
                        _ => return Err(format!("unsupported resource duration {item}")),
                    };
                    let res = self
                        .sim
                        .rules()
                        .resources
                        .iter()
                        .find(|r| r.key == item["resource"] && r.class == class)
                        .ok_or_else(|| format!("expected {class:?} resource {item}"))?;
                    payment.resources.push((res.kind, amount(item)?));
                    if give {
                        Exchange::GiveResource
                    } else {
                        Exchange::RequestResource
                    }
                }
                (Some("89431d84"), Some("00000000"))
                    if item["duration"] == 0 && payment.favor == 0 =>
                {
                    payment.favor = amount(item)?;
                    if give {
                        Exchange::GiveFavor
                    } else {
                        Exchange::RequestFavor
                    }
                }
                (Some("05eb0df7"), Some("00000000"))
                    if item["duration"] == 0 && payment.gold == 0 =>
                {
                    payment.gold = amount(item)?;
                    if give {
                        Exchange::GiveGold
                    } else {
                        Exchange::RequestGold
                    }
                }
                (Some("05eb0df7"), Some("00000000"))
                    if item["duration"] == DURATION && payment.gold_per_turn == 0 =>
                {
                    payment.gold_per_turn = amount(item)?;
                    if give {
                        Exchange::GiveGoldPerTurn
                    } else {
                        Exchange::RequestGoldPerTurn
                    }
                }
                (Some("00000000"), Some("f18dfd9a"))
                    if item["duration"] == self.sim.state().game_speed().half(30)
                        && !payment.open_borders =>
                {
                    payment.open_borders = true;
                    if give {
                        Exchange::GiveOpenBorders
                    } else {
                        Exchange::RequestOpenBorders
                    }
                }
                _ => return Err(format!("unsupported deal item {item}")),
            };
            terms.exchange_order.push(exchange);
        }
        Ok(terms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_sim::Simulator;
    use serde_json::json;

    #[test]
    fn upfront_payments_settle_once_after_both_parties_consent() {
        let mut state = Simulator::new_stock(Default::default()).snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        let (seller, buyer) = (seat(0), seat(1));
        world.set_met(seller, buyer);
        world.player_mut(seller).unwrap().set_gold(0);
        world.player_mut(buyer).unwrap().set_gold(700);
        world.player_mut(seller).unwrap().strategic_stock_mut()
            [c6_core::ResourceKind::Iron.index()] = 20;
        let mut game = Game::new(Simulator::from_snapshot(state));
        let order = json!({"owner":0,"target":1,"items":[
            {"type":"c03f9783","subtype":"00000000","duration":0,"from":0,"to":1,"resource":"iron","amount":20},
            {"type":"05eb0df7","subtype":"00000000","duration":0,"from":1,"to":0,"amount":7}
        ]});
        game.deal(seller, &order).unwrap();
        let state = game.sim.state();
        for (who, gold, iron) in [(seller, 700, 0), (buyer, 0, 20)] {
            let player = state.players().get(who).unwrap();
            assert_eq!(player.gold, gold);
            assert_eq!(player.strategic_amount(c6_core::ResourceKind::Iron), iron);
        }
        assert!(state.diplomacy().deals().is_empty());
        assert!(game.deal(seller, &order).is_err());
    }

    #[test]
    fn favor_uses_the_working_offer_amount_once_and_requires_a_valid_balance() {
        let mut state = Simulator::new_stock(Default::default()).snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        let (buyer, seller) = (seat(0), seat(1));
        world.set_met(buyer, seller);
        world.player_mut(buyer).unwrap().set_diplomatic_favor(0);
        world.player_mut(seller).unwrap().set_diplomatic_favor(18);
        world.player_mut(buyer).unwrap().set_gold(5000);
        let mut game = Game::new(Simulator::from_snapshot(state));
        let mut order = json!({"owner":0,"target":1,"items":[
            {"type":"89431d84","subtype":"00000000","duration":0,"from":1,"to":0},
            {"type":"05eb0df7","subtype":"00000000","duration":0,"from":0,"to":1,"amount":7}
        ]});
        assert!(game.deal_terms(&order).is_err());
        order["items"][0]["amount"] = json!(18);
        game.deal(buyer, &order).unwrap();
        assert_eq!(
            game.sim
                .state()
                .players()
                .get(buyer)
                .unwrap()
                .diplomatic_favor,
            18
        );
        assert_eq!(
            game.sim
                .state()
                .players()
                .get(seller)
                .unwrap()
                .diplomatic_favor,
            0
        );
        assert!(game.deal(buyer, &order).is_err());
        order["owner"] = json!(1);
        order["target"] = json!(0);
        let terms = game.deal_terms(&order).unwrap();
        assert_eq!(terms.give.favor, 18);
        assert_eq!(
            terms.exchange_order,
            [Exchange::GiveFavor, Exchange::RequestGold]
        );
        order["items"][0]["duration"] = json!(30);
        assert!(game.deal_terms(&order).is_err());
    }

    #[test]
    fn one_time_and_recurring_gold_keep_separate_amounts() {
        let game = Game::new(Simulator::new_stock(Default::default()));
        // Standard 45, 175336. A single offer can contain both forms of gold.
        let mut order = json!({"owner":3,"target":4,"items":[
            {"type":"c03f9783","subtype":"00000000","duration":30,"from":4,"to":3,"resource":"truffles","amount":1},
            {"type":"00000000","subtype":"f18dfd9a","duration":30,"from":3,"to":4},
            {"type":"05eb0df7","subtype":"00000000","duration":0,"from":3,"to":4,"amount":7},
            {"type":"05eb0df7","subtype":"00000000","duration":30,"from":3,"to":4,"amount":2}
        ]});
        let terms = game.deal_terms(&order).unwrap();
        assert_eq!((terms.give.gold, terms.give.gold_per_turn), (7, 2));
        assert_eq!(
            terms.exchange_order,
            [
                Exchange::RequestResource,
                Exchange::GiveOpenBorders,
                Exchange::GiveGold,
                Exchange::GiveGoldPerTurn
            ]
        );
        order["items"][3]["duration"] = json!(0);
        assert!(game.deal_terms(&order).is_err());
    }

    #[test]
    fn strategic_stocks_and_luxury_copies_use_distinct_durations() {
        let game = Game::new(Simulator::new_stock(Default::default()));
        // Standard 44, 151000. Rome requests both horses and salt.
        let mut order = json!({"owner":2,"target":0,"items":[
            {"type":"c03f9783","subtype":"00000000","duration":0,"from":0,"to":2,"resource":"horses","amount":20},
            {"type":"c03f9783","subtype":"00000000","duration":30,"from":0,"to":2,"resource":"salt","amount":1},
            {"type":"c03f9783","subtype":"00000000","duration":0,"from":2,"to":0,"resource":"iron","amount":20},
            {"type":"05eb0df7","subtype":"00000000","duration":30,"from":2,"to":0,"amount":4}
        ]});
        let terms = game.deal_terms(&order).unwrap();
        assert_eq!(terms.give.resources, [(c6_core::ResourceKind::Iron, 20)]);
        assert_eq!(
            terms.request.resources[0],
            (c6_core::ResourceKind::Horses, 20)
        );
        let (salt, n) = terms.request.resources[1];
        assert_eq!(game.sim.rules().resource(salt).key, "salt");
        assert_eq!(n, 1);
        assert_eq!(
            terms.exchange_order,
            [
                Exchange::RequestResource,
                Exchange::RequestResource,
                Exchange::GiveResource,
                Exchange::GiveGoldPerTurn,
            ]
        );
        order["items"][0]["duration"] = json!(30);
        assert!(game.deal_terms(&order).is_err());
        order["items"][0]["duration"] = json!(0);
        order["items"][1]["duration"] = json!(0);
        assert!(game.deal_terms(&order).is_err());
    }
}
