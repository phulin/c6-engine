//! No staged unlocks, exploration or economic grants. Qin's starting
//! Warrior heads east, toward Zanzibar. Both majors pursue Foreign Trade.
use c6_ai::{HeuristicPolicy, NpcDriver, Policy};
use c6_core::{CivicKind, UnitKind};
use c6_core::{PlayerId, Rng};
use c6_rules::{CityState, Leader};
use c6_sim::state::{PlayerKind, ProductionItem};
use c6_sim::{
    CityOrder, Command, MovementOrder, Obligation, ProgressionOrder, Simulator, UnitOrder,
    economy::trade,
};
use c6_view::PlayerView;

const QIN: PlayerId = PlayerId::new(1);

fn orders(v: &PlayerView<'_>, rng: &mut Rng) -> Command {
    if let Some((settler, _)) = v
        .owned_units()
        .find(|(id, u)| u.kind == UnitKind::Settler && v.can_found_city(*id))
    {
        return Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        });
    }
    if v.actor() == QIN {
        if let Some((trader, destination)) = v.owned_units().find_map(|(id, u)| {
            if u.kind != UnitKind::Trader {
                return None;
            }
            v.legal_trade_destinations(id)
                .first()
                .map(|&dest| (id, dest))
        }) {
            return Command::Unit(UnitOrder::EstablishTradeRoute {
                trader,
                destination,
            });
        }
        // Scout the gap even if a patrol revealed the capital. Follow
        // with newly trained Warriors to guard the road against plunder.
        if let Some((unit, to)) = v
            .owned_units()
            .filter(|(_, u)| u.kind == UnitKind::Warrior && u.plot.index() < 499)
            .find_map(|(id, u)| {
                v.iter_legal_step_moves(id)
                    .find(|p| p.index() == u.plot.index() + 1)
                    .map(|to| (id, to))
            })
        {
            return Command::Movement(MovementOrder::MoveUnit { unit, to });
        }
    }
    match v.iter_obligations().next() {
        Some(Obligation::ChooseCivic)
            if v.iter_available_civics()
                .collect::<Vec<_>>()
                .contains(&CivicKind::ForeignTrade) =>
        {
            Command::Progression(ProgressionOrder::ChooseCivic {
                civic: CivicKind::ForeignTrade,
            })
        }
        Some(Obligation::ChooseProduction(city)) => {
            let item = [
                ProductionItem::Unit(UnitKind::Trader),
                ProductionItem::Building(c6_core::BuildingKind::Monument),
                ProductionItem::Unit(UnitKind::Warrior),
            ]
            .into_iter()
            .find(|&item| v.production_cost(city, item).is_some())
            .unwrap();
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            })
        }
        Some(_) => HeuristicPolicy::new().choose_command(v, rng),
        None => Command::EndTurn,
    }
}

#[test]
fn qin_trains_dispatches_and_gets_zanzibars_post_from_the_returning_trader() {
    let mut sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let mut start = None;

    let mut outbound = None;
    let mut market = None;
    for _ in 0..5000 {
        let actor = sim.state().active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        assert!(v.turn() < 95, "Qin route stalled at {start:?}");
        if actor == QIN
            && let Some((turn, destination, duration)) = start
        {
            let origin = v.player().capital;
            if let Some(observed) = v.foreign_market(origin, destination) {
                let saved = bincode::serialize(&observed).unwrap();
                market = Some(bincode::deserialize(&saved).unwrap());
            }
            let elapsed = v.turn() - turn;
            if elapsed > duration {
                assert!(v.observed_trading_post(destination));
                assert!(
                    sim.state()
                        .trade_routes()
                        .iter()
                        .all(|(_, route)| route.owner != QIN)
                );
                assert_eq!(elapsed, duration + 1);
                let market = market.as_ref().expect("Zanzibar observed en route");
                assert!(v.trade_search().bid(origin, origin, Some(market)).is_none());
                let bid = v
                    .trade_search()
                    .bid(origin, destination, Some(market))
                    .unwrap();
                assert_eq!(
                    bid.dispatched_q8.hundredths().gold,
                    bid.forecast_q8.hundredths().gold + 100
                );
                let trader = v
                    .owned_units()
                    .find_map(|(id, _)| (v.idle_trader_origin(id) == Some(origin)).then_some(id))
                    .unwrap();
                sim.execute(
                    QIN,
                    Command::Unit(UnitOrder::EstablishTradeRoute {
                        trader,
                        destination,
                    }),
                )
                .unwrap();
                assert_eq!(
                    trade::city_trade_route_yields(sim.state(), origin),
                    bid.dispatched_q8.hundredths()
                );
                return;
            } else {
                assert!(!v.observed_trading_post(destination));
                let income = trade::city_trade_route_yields(sim.state(), origin);
                assert!(income.gold >= 300);
            }
        }
        let decision = if v.player().kind == PlayerKind::Major {
            orders(&v, &mut rng).into()
        } else {
            npc.decide(&sim)
        };
        let cmd = decision.command().clone();
        let dispatch =
            matches!(cmd, Command::Unit(UnitOrder::EstablishTradeRoute { .. })) && actor == QIN;
        sim.execute_decision(actor, decision).unwrap();
        // A plundered convoy must earn its post from scratch. Only the
        // matching trader's destruction permits a replacement dispatch.

        if outbound.is_some_and(|id| sim.state().units().get(id).is_none()) {
            assert!(
                !sim.state()
                    .trade_routes()
                    .iter()
                    .any(|(_, r)| r.owner == QIN)
            );
            start = None;
            market = None;
            outbound = None;
        }
        if dispatch {
            let s = sim.state();
            let route = s
                .trade_routes()
                .iter()
                .find(|(_, r)| r.owner == QIN)
                .unwrap()
                .1;
            let target = s.cities().get(route.destination).unwrap();
            assert_eq!(
                s.players().get(target.owner).unwrap().city_state,
                Some(CityState::Zanzibar)
            );
            assert!(route.turns_remaining >= 20);
            outbound = Some(route.trader_unit);
            start = Some((
                s.turn(),
                route.destination,
                u32::from(route.turns_remaining),
            ));
            let saved = bincode::serialize(s).unwrap();
            let restored = bincode::deserialize(&saved).unwrap();
            assert_eq!(s, &restored);
            sim = Simulator::from_snapshot(restored);
        }
    }
    panic!("trade route did not complete");
}
