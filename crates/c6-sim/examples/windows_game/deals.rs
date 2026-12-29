//! Convert recorded working deals to ordinary proposal and reply commands.
use super::{Check, Command, Game, PlayerId, Value, num, seat};
use c6_sim::diplomacy::deals::{DURATION, Order};
use c6_state::diplomacy::{Exchange, Terms};

impl Game {
    pub(super) fn deal(&mut self, actor: PlayerId, a: &Value) -> Check<()> {
        let items = a["items"]
            .as_array()
            .ok_or("missing working deal, prepare with game.py --deals-from")?;
        if let Some(effect) = a["effects"].as_array().and_then(|effects| effects.first()) {
            return Err(format!("unsupported deal effect {effect}"));
        }
        let target = seat(num(&a["target"]));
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
            let amount = || -> Check<u16> {
                item["amount"]
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .filter(|&v| v > 0)
                    .ok_or_else(|| format!("invalid amount {item}"))
            };
            let exchange = match (item["type"].as_str(), item["subtype"].as_str()) {
                (Some("c03f9783"), Some("00000000")) if item["duration"] == DURATION => {
                    let res = self
                        .sim
                        .rules()
                        .resources
                        .iter()
                        .find(|r| {
                            r.key == item["resource"] && r.class == c6_rules::ResourceClass::Luxury
                        })
                        .ok_or_else(|| format!("unknown luxury {item}"))?;
                    payment.resources.push((res.kind, amount()?));
                    if give {
                        Exchange::GiveResource
                    } else {
                        Exchange::RequestResource
                    }
                }
                (Some("05eb0df7"), Some("00000000"))
                    if item["duration"] == DURATION && payment.gold_per_turn == 0 =>
                {
                    payment.gold_per_turn = amount()?;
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
        self.issue(actor, Command::Deal(Order::Offer { to: target, terms }))?;
        self.issue(target, Command::Deal(Order::Accept { from: actor }))
    }
}
