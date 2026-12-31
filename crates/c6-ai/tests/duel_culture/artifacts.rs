//! From the first settlement to the first artifact, with no staged grants.
use super::*;
use c6_core::CivicKind;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use c6_sim::CultureOrder;
use c6_sim::combat::strikes::Site as StrikeSite;

fn requires(v: &PlayerView<'_>, target: CivicKind, candidate: CivicKind) -> bool {
    target == candidate
        || v.rules()
            .civic(target)
            .prereqs
            .iter_ones()
            .any(|i| requires(v, CivicKind::new(i as u16), candidate))
}

fn orders(
    sim: &Simulator,
    v: &PlayerView<'_>,
    rng: &mut Rng,
    center: PlotId,
    marched: bool,
) -> Command {
    let a = v.rules().archaeology.unwrap();
    let city = v.player().capital;
    if city.is_none() {
        return direct(sim, v, rng, center, marched);
    }
    match v.iter_obligations().next() {
        Some(Obligation::Vote(_)) => {
            // Alternate opposition in regular sessions. Identical votes by
            // both leaders win the game diplomatically before the expedition.
            let mut cmd = direct(sim, v, rng, center, marched);
            if let Command::Vote(ref mut ballot) = cmd {
                if matches!(
                    ballot.choice.target,
                    c6_sim::state::congress::Target::Player(_)
                ) {
                    ballot.choice.target = c6_sim::state::congress::Target::Player(ROME);
                    ballot.choice.support = false;
                } else if (v.turn() / 30) % 2 == v.actor().raw() {
                    ballot.choice.support = !ballot.choice.support;
                }
            }
            return cmd;
        }
        Some(Obligation::ChooseCivic) => {
            let civic = v
                .iter_available_civics()
                .min_by_key(|&c| {
                    if requires(v, CivicKind::DramaAndPoetry, c) {
                        0
                    } else if requires(v, a.history, c) {
                        1
                    } else {
                        2
                    }
                })
                .unwrap();
            return Command::Progression(ProgressionOrder::ChooseCivic { civic });
        }
        Some(Obligation::ChooseProduction(city)) => {
            let item = v
                .iter_producible_items(city)
                .collect::<Vec<_>>()
                .into_iter()
                .min_by_key(|&item| match item {
                    RepairBuilding(_) | RepairDistrict(_) => 0,
                    Unit(u) if u == a.archaeologist => 1,
                    District { kind, .. } if kind == DistrictKind::TheaterSquare => 2,
                    Building(b)
                        if [BuildingKind::Monument, BuildingKind::Amphitheater, a.museum]
                            .contains(&b) =>
                    {
                        3
                    }
                    Building(b)
                        if [
                            BuildingKind::Granary,
                            BuildingKind::Market,
                            BuildingKind::AncientWalls,
                        ]
                        .contains(&b) =>
                    {
                        4
                    }
                    District { kind, .. } if kind == DistrictKind::CommercialHub => 4,
                    Unit(k)
                        if k == UnitKind::Trader && v.owned_units().all(|(_, u)| u.kind != k) =>
                    {
                        4
                    }
                    Project(k) if v.rules().project(k).key == "theater_square_festival" => 5,
                    Project(_) => 6,
                    Unit(u) if u == UnitKind::Warrior => 7,
                    _ => 8,
                })
                .unwrap();
            return Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            });
        }
        Some(_) => return direct(sim, v, rng, center, marched),
        None => {}
    }
    // Keep the museum and the trade routes funding the expedition defended.
    if let Some(target) = v.iter_site_strikes(StrikeSite::City(city)).next() {
        return Command::Combat(c6_sim::CombatOrder::Strike(StrikeSite::City(city), target));
    }
    if !marched
        && v.turn() > 30
        && let Some((unit, _)) = v.owned_units().find(|(unit, u)| {
            u.kind == UnitKind::Warrior
                && c6_sim::movement::exploration::can_automate_explore(
                    sim.state(),
                    v.actor(),
                    *unit,
                )
                && u.standing_order == c6_sim::state::StandingOrder::None
        })
    {
        return Command::Movement(MovementOrder::AutomateExplore { unit });
    }
    if let Some((trader, destination)) = v
        .owned_units()
        .filter(|(_, u)| u.kind == UnitKind::Trader)
        .find_map(|(unit, _)| {
            let origin = v.idle_trader_origin(unit)?;
            let destination = v
                .legal_trade_destinations(unit)
                .into_iter()
                .max_by_key(|&id| {
                    v.trade_search()
                        .bid(origin, id, None)
                        .map(|offer| offer.dispatched_q8.gold)
                })?;
            Some((unit, destination))
        })
    {
        return Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        });
    }
    for (unit, u) in v.owned_units().filter(|(_, u)| u.kind == a.archaeologist) {
        if c6_sim::progression::archaeology::extractable(sim.state(), v.actor(), unit).is_some() {
            return Command::Culture(CultureOrder::ExtractArtifact { unit });
        }
        if !marched && !u.movement.is_zero() {
            let mut q = v.spatial_queries(Default::default());
            let destination = v
                .player()
                .discovered
                .iter_ones()
                .map(|i| PlotId::new(i as u32))
                .filter(|&p| {
                    v.remembered_plot(p).unwrap().resource == a.antiquity
                        && q.route(unit, p).is_some()
                })
                .min_by_key(|&p| v.distance(u.plot, p))
                .or_else(|| q.frontier(unit)?.last().map(|a| a.plot));
            if let Some(destination) = destination {
                return Command::Movement(MovementOrder::MoveTo { unit, destination });
            }
        }
    }
    for item in [
        Building(BuildingKind::Amphitheater),
        Building(a.museum),
        Unit(a.archaeologist),
    ] {
        if v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)
            .is_some_and(|cost| cost <= v.player().gold)
        {
            return Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item,
            });
        }
    }
    direct(sim, v, rng, center, marched)
}

#[test]
fn natural_history_excavation_and_attribution_survive_reload() {
    let mut sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut npc = NpcDriver::new();
    let mut rng = sim.state().rng().policy;
    let center = sim.state().board().geometry().plot_at(22, 12).unwrap();
    let mut marched = [0; 2];
    for _ in 0..50000 {
        let actor = sim.state().active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let t = v.turn();
        let decision = if v.player().kind != PlayerKind::Major {
            npc.decide(&sim)
        } else {
            npc.observe_major(&v);
            if let Some(a) = c6_sim::progression::archaeology::pending(sim.state(), actor) {
                let offer = a.pending.unwrap();
                assert_eq!(
                    sim.state().archaeology().assignment(a.unit).map(|a| a.city),
                    Some(a.city)
                );
                assert!(
                    v.iter_obligations()
                        .any(|o| o == Obligation::ChooseArtifactPlayer(a.unit))
                );
                let before = v.work_tourism(a.city).unwrap();
                reload(&mut sim, &mut npc, &mut rng);
                let v = PlayerView::from_simulator(&sim, actor).unwrap();
                assert_eq!(
                    c6_sim::progression::archaeology::pending(sim.state(), actor),
                    Some(a)
                );
                let player = v.artifact_player_choices().last().unwrap();
                sim.execute(
                    actor,
                    Command::Culture(CultureOrder::ChooseArtifactPlayer { player }),
                )
                .unwrap();
                let v = PlayerView::from_simulator(&sim, actor).unwrap();
                assert_eq!(
                    c6_sim::progression::archaeology::pending(sim.state(), actor),
                    None
                );
                let work = v
                    .own_city(a.city)
                    .unwrap()
                    .works
                    .iter()
                    .find(|w| w.creator == a.unit)
                    .unwrap();
                assert_eq!(
                    work.artifact,
                    Some(c6_sim::state::archaeology::Artifact {
                        origin: player,
                        ..offer
                    })
                );
                assert_eq!(v.work_tourism(a.city), Some(before + 3));
                eprintln!("T{t} {actor:?} {offer:?}");
                return;
            }
            let cmd = orders(&sim, &v, &mut rng, center, marched[actor.index()] == t);
            if cmd == Command::EndTurn {
                npc.finish_major(&v);
            }
            if matches!(cmd, Command::Movement(_)) {
                marched[actor.index()] = t;
            }
            if let Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                item,
                ..
            }) = cmd
            {
                eprintln!("T{t} {actor:?} purchases {item:?}");
            }
            if let Command::Progression(ProgressionOrder::ChooseCivic { civic }) = cmd {
                if civic == v.rules().archaeology.unwrap().history {
                    eprintln!("T{t} {actor:?} starts Natural History");
                }
            }
            cmd.into()
        };
        let cmd = decision.command().clone();
        sim.execute_decision(actor, decision)
            .unwrap_or_else(|e| panic!("{t} {actor:?} {cmd:?} {e:?}"));
        assert!(
            sim.state().victory().is_none(),
            "{:?}",
            sim.state().victory()
        );
    }
    panic!("No excavation");
}
