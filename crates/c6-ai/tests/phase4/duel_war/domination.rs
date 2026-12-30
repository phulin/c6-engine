//! Controlled assaults on the default Duel and changes of sovereignty.
use super::*;
use c6_core::{BuildingKind, UnitKind};
use c6_rules::{GovernorKind, WorkKind};
use c6_sim::MatchConfig;
use c6_sim::state::{
    Phase, VictoryKind,
    espionage::{Spy, Station},
    works::{Slot, Venue, Work},
};

fn restore(sim: &Simulator) -> Simulator {
    let bytes = bincode::serialize(sim.state()).unwrap();
    let s = bincode::deserialize(&bytes).unwrap();
    Simulator::from_snapshot(s).with_runtime_verification(true)
}

fn keep(city: CityId) -> Command {
    Command::City(CityOrder::ResolveCapture {
        city,
        disposition: Choice::Keep,
    })
}

fn agent(owner: PlayerId, city: CityId) -> Spy {
    Spy {
        station: Some(Station {
            owner,
            city,
            assignment: None,
        }),
        ..Default::default()
    }
}

fn captive(jailer: PlayerId) -> Spy {
    Spy {
        rank: 2,
        captured_by: Some(jailer),
        ..Default::default()
    }
}

fn palace(w: &mut WorldMut<'_>, city: CityId) {
    let slot = Slot {
        city,
        venue: Venue::Building(BuildingKind::Palace),
        index: 0,
    };
    w.edit_works(city, |works| {
        works.push(Work {
            relic: None,
            authorship: None,
            artifact: None,
            kind: WorkKind::Writing,
            creator: UnitId::new(51),
            slot,
            movable_on: 15,
        })
    });
}

#[test]
fn seeded_duel_declares_invades_eliminates_and_replays_the_decision() {
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .with_runtime_verification(true);
    for (owner, expected) in [
        (A, None),
        (B, None),
        (C, Some(c6_rules::CityState::Ayutthaya)),
        (D, Some(c6_rules::CityState::Zanzibar)),
    ] {
        let p = sim.state().players().get(owner).unwrap();
        assert_eq!(p.city_state, expected);
        let settler = *p
            .units
            .iter()
            .find(|&&id| sim.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.trace_decision(
            owner,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: p.name.clone(),
            }),
        )
        .unwrap();
        if owner == A || owner == B {
            let city = sim.state().players().get(owner).unwrap().capital;
            for order in [
                Command::Progression(ProgressionOrder::ChooseTech {
                    tech: c6_core::TechKind::Pottery,
                }),
                Command::Progression(ProgressionOrder::ChooseCivic {
                    civic: c6_core::CivicKind::CodeOfLaws,
                }),
                Command::City(CityOrder::SetProduction {
                    city,
                    item: c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
                }),
            ] {
                sim.trace_decision(owner, order).unwrap();
            }
        }
        sim.trace_decision(owner, Command::EndTurn).unwrap();
    }
    while sim.state().active_player() != A {
        sim.trace_decision(sim.state().active_player(), Command::EndTurn)
            .unwrap();
    }
    // Stage one mounted attacker outside the border. All moves from here,
    // including the declaration, are player orders on the original map.
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = w.state().players().get(A).unwrap().capital;
    let target = w.state().players().get(B).unwrap().capital;
    let center = w.state().cities().get(target).unwrap().plot;
    let b = w.state().board();
    let free = |p| b.is_passable_land(p) && !w.state().units().iter().any(|(_, u)| u.plot == p);
    let (border, start) = b
        .geometry()
        .neighborhood(center, 1)
        .filter(|&p| p != center && free(p))
        .find_map(|p| {
            b.geometry()
                .neighborhood(p, 1)
                .find(|&q| free(q) && b.owner(q).is_none() && !b.crosses_river(q, p))
                .map(|q| (p, q))
        })
        .unwrap();
    let attacker = spawn(&mut w, A, UnitKind::Horseman, 0);
    w.move_unit(attacker, start);
    w.set_met(A, B);
    w.edit_city(target, |c| {
        c.hp = 20;
        c.siphoned_gold = 72;
    });
    palace(&mut w, target);
    w.assign_governor(B, GovernorKind::Victor, target);
    w.add_spy_sources(A, B, target, 20);
    w.edit_spies(A, |spies| {
        spies.extend([Some(agent(B, target)), Some(captive(B))])
    });
    w.edit_spies(B, |spies| {
        spies.extend([Some(agent(A, home)), Some(captive(A))])
    });
    c6_sim::visibility::refresh_all(&mut w);
    let mut direct = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut replay = restore(&direct);
    let commands = [
        Command::Diplomacy(DeclareWar { target: B }),
        Command::Movement(MovementOrder::MoveUnit {
            unit: attacker,
            to: border,
        }),
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Melee,
            plot: center,
        }),
        keep(target),
    ];
    let bytes = bincode::serialize(&commands).unwrap();
    let recorded: [Command; 4] = bincode::deserialize(&bytes).unwrap();
    let turn = direct.state().turn();
    for (i, (order, stored)) in commands.into_iter().zip(recorded).enumerate() {
        let events = direct.trace_decision(A, order).unwrap();
        assert_eq!(replay.trace_decision(A, stored).unwrap(), events);
        assert_eq!(direct.state(), replay.state());
        let s = direct.state();
        assert_eq!(s.turn(), turn);
        if i < 2 {
            assert!(s.is_at_war(A, B));
            assert!(s.pending_victory().is_none());
        } else if i == 2 {
            assert!(events.iter().any(
                |e| matches!(e,c6_sim::Observation::CombatResolved{city_captured:Some(id),..} if *id==target)
            ));
            assert!(
                events
                    .iter()
                    .all(|e| !matches!(e, c6_sim::Observation::VictoryAchieved { .. }))
            );
            assert_eq!(s.pending_victory().unwrap().kind, VictoryKind::Domination);
            assert_eq!(s.pending_capture().unwrap().city, target);
            assert!(s.victory().is_none());
            assert!(!s.is_at_war(A, B));
            let defeated = s.players().get(B).unwrap();
            assert!(!defeated.alive && defeated.units.is_empty());
            assert_eq!(defeated.original_capital, target);
            assert!(defeated.capital.is_none());
            assert!(defeated.governor_at(target).is_none());
            assert!(defeated.espionage.spies.iter().all(Option::is_none));
            let city = s.cities().get(target).unwrap();
            assert!(city.works.is_empty() && !city.has_building(BuildingKind::Palace));
            assert_eq!(city.siphoned_gold, 0);
            assert_eq!(s.units().get(attacker).unwrap().plot, center);
            let intel = &s.players().get(A).unwrap().espionage;
            assert_eq!(intel.sources_until(B, target), 0);
            assert_eq!(intel.spies[0], Some(agent(A, home)));
            assert_eq!(
                intel.spies[1],
                Some(Spy {
                    rank: 2,
                    ..agent(A, home)
                })
            );
            assert_eq!(
                view(&direct, A)
                    .legal_dispositions(target)
                    .collect::<Vec<_>>(),
                [Choice::Keep]
            );
            assert!(replay.trace_decision(A, Command::EndTurn).is_err());
            replay = restore(&replay);
        } else {
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(e, c6_sim::Observation::VictoryAchieved { .. }))
                    .count(),
                1
            );

            let win = s.victory().unwrap();
            assert_eq!(
                (win.kind, win.winner, win.turn),
                (VictoryKind::Domination, A, turn)
            );
            assert_eq!(s.phase(), Phase::Finished);
            assert!(s.pending_capture().is_none() && s.pending_victory().is_none());
            assert!(!s.cities().get(target).unwrap().occupied);
        }
    }
}

#[test]
fn palace_and_agents_move_to_the_largest_unoccupied_city_and_routes_end() {
    let (mut sim, (capital, successor, trader, attacker)) = scenario(&[Major, Major], |w| {
        found(w, A, 2);
        let capital = found(w, B, 8);
        let successor = found(w, B, 14);
        let occupied = found(w, B, 20);
        w.edit_city(occupied, |c| {
            c.occupied = true;
            c.population = 7;
            c.owner_before_occupation = Some(A);
        });
        w.edit_city(successor, |c| c.population = 3);
        palace(w, capital);
        w.edit_spies(B, |agents| agents.push(Some(agent(B, capital))));
        let trader = spawn(w, B, UnitKind::Trader, 10);
        w.add_trade_route(c6_sim::state::TradeRoute {
            origin: capital,
            destination: successor,
            owner: B,
            trader_unit: trader,
            path: (8..=14).map(plot).collect(),
            turns_remaining: 12,
            started_turn: 1,
        });
        w.set_war(A, B, true);
        w.edit_city(capital, |c| c.hp = 1);
        (
            capital,
            successor,
            trader,
            spawn(w, A, UnitKind::Warrior, 7),
        )
    });
    attack(&mut sim, attacker, 8);
    let s = sim.state();
    let p = s.players().get(B).unwrap();
    assert_eq!((p.capital, p.original_capital), (successor, capital));
    assert_eq!(p.espionage.spies[0], Some(agent(B, successor)));
    assert!(s.trade_routes().is_empty() && s.trade_itinerary(capital, successor).is_none());
    assert_eq!(s.units().get(trader).unwrap().plot, plot(14));
    assert!(s.units().get(trader).unwrap().movement.is_zero());
    let next = s.cities().get(successor).unwrap();
    assert!(next.has_building(BuildingKind::Palace));
    assert!(next.works.is_empty());
    assert!(s.cities().get(capital).unwrap().works.is_empty());
    let mut resumed = restore(&sim);
    resumed.trace_decision(A, keep(capital)).unwrap();
    assert_eq!(
        resumed.state().victory().unwrap().kind,
        VictoryKind::Domination
    );
    assert!(resumed.state().players().get(B).unwrap().alive);
}

#[test]
fn subsequent_liberation_cannot_rescind_an_already_satisfied_requirement() {
    let (mut sim, (capital, attacker)) = scenario(&[Major, Major, PlayerKind::FreeCities], |w| {
        found(w, A, 2);
        let capital = found(w, B, 8);
        w.transfer_city(capital, C);
        assert_eq!(lifecycle::reconcile_defeats(w), [B]);
        assert!(lifecycle::evaluate_victory(w.state()).is_none());
        w.edit_city(capital, |c| c.hp = 1);
        w.set_war(A, C, true);
        (capital, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, attacker, 8);
    let claim = sim.state().pending_victory().unwrap();
    assert_eq!(claim.kind, VictoryKind::Domination);
    let mut branch = restore(&sim);
    branch
        .trace_decision(
            A,
            Command::City(CityOrder::ResolveCapture {
                city: capital,
                disposition: Choice::Liberate,
            }),
        )
        .unwrap();
    let s = branch.state();
    assert_eq!(s.victory(), Some(claim));
    let restored = s.players().get(B).unwrap();
    assert!(restored.alive && restored.capital == capital);
    assert!(
        s.cities()
            .get(capital)
            .unwrap()
            .has_building(BuildingKind::Palace)
    );
}

#[test]
fn only_off_map_agents_resume_after_liberation() {
    use c6_sim::state::espionage::{Assignment, Mission};
    let (mut sim, (capital, home, attacker)) = scenario(&[Major; 3], |w| {
        let home = found(w, A, 2);
        let capital = found(w, B, 8);
        found(w, C, 16);
        let mut traveling = agent(A, home);
        traveling.station.as_mut().unwrap().assignment = Some(Assignment {
            mission: Mission::Travel,
            completes: 4,
            siphon: 0,
        });
        w.edit_spies(B, |spies| {
            spies.extend([Some(agent(A, home)), Some(captive(C)), Some(traveling)])
        });
        w.edit_spies(A, |spies| spies.push(Some(captive(B))));
        w.transfer_city(capital, C);
        assert_eq!(lifecycle::reconcile_defeats(w), [B]);
        assert_eq!(
            w.state().players().get(A).unwrap().espionage.spies[0],
            Some(Spy {
                rank: 2,
                ..agent(A, home)
            })
        );
        w.set_war(A, C, true);
        w.edit_city(capital, |c| c.hp = 1);
        (capital, home, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, attacker, 8);
    let mut branch = restore(&sim);
    branch
        .trace_decision(
            A,
            Command::City(CityOrder::ResolveCapture {
                city: capital,
                disposition: Choice::Liberate,
            }),
        )
        .unwrap();
    assert!(branch.state().victory().is_none());
    let mut state = branch.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(4);
    c6_sim::espionage::settle(&mut w, B);
    assert_eq!(
        state.players().get(B).unwrap().espionage.spies,
        [None, None, Some(agent(A, home))]
    );
}

#[test]
fn wartime_recovery_of_own_foundation_is_automatic_until_cession() {
    for ceded in [false, true] {
        let (mut sim, (city, unit)) = scenario(&[Major, Major], |w| {
            found(w, A, 2);
            let city = found(w, A, 8);
            found(w, B, 14);
            w.transfer_city(city, B);
            w.edit_city(city, |c| {
                c.hp = 1;
                c.owner_before_occupation = Some(A);
                c.occupied = true;
            });
            w.set_occupation_claim(B, A, true);
            w.set_war(A, B, true);
            if ceded {
                diplomacy::apply_make_peace(w, A, B);
                w.set_turn(20);
                w.set_war(A, B, true);
            }
            (city, spawn(w, A, UnitKind::Warrior, 7))
        });
        attack(&mut sim, unit, 8);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.owner, A);
        assert_eq!(c.owner_before_occupation, Some(if ceded { B } else { A }));
        assert!(s.pending_capture().is_none());
        assert!(!s.diplomacy().get(B, A).occupies_original_city);
        assert_eq!(s.players().get(A).unwrap().city_captured_turn, None);
    }
}
