use super::pacts::reload;
use super::*;
use c6_sim::{CombatOrder, DiplomacyOrder, MovementOrder, ProgressionOrder};
use c6_sim::{diplomacy, progression};
use c6_state::diplomacy::{Deal, Payment, Terms};
const MAJOR: PlayerKind = PlayerKind::Major;
const MINOR: PlayerKind = PlayerKind::CityState;

fn enforce(w: &mut WorldMut<'_>, host: PlayerId) {
    w.player_mut(host)
        .unwrap()
        .insert_civic(stock_rules().1.c_early_empire);
}
fn foreign(s: &GameState, unit: UnitId, host: PlayerId) -> bool {
    s.board().owner(s.units().get(unit).unwrap().plot) == Some(host)
}
fn route(sim: &Simulator, unit: UnitId, x: u32, expected: bool) {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    let dest = plot(x);
    assert_eq!(view.can_step(unit, dest), expected);
    assert_eq!(
        sim.validate(
            A,
            &Command::Movement(MovementOrder::MoveUnit { unit, to: dest })
        )
        .is_ok(),
        expected
    );
    let mut q = view.spatial_queries();
    assert_eq!(
        q.reach(unit, 1)
            .iter()
            .any(|a| a.plot == dest && a.can_stop),
        expected
    );
    assert_eq!(q.route(unit, dest).is_some(), expected);
}

#[test]
fn early_empire_closes_a_previously_open_border_for_step_search_and_execution() {
    let ids = stock_rules().1;
    for kind in [ids.warrior, ids.missionary, ids.trader] {
        for closed in [false, true] {
            let (mut sim, id) = scenario(&[MAJOR; 2], |w| {
                found(w, A, 2);
                found(w, B, 12);
                w.set_met(A, B);
                if closed {
                    enforce(w, B);
                }
                spawn(w, A, kind, 10)
            });
            let allowed = kind == ids.missionary || (kind == ids.warrior && !closed);
            route(&sim, id, 11, allowed);
            assert!(!sim.state().diplomacy().has_open_borders(B, A));
            assert_eq!(
                sim.execute(
                    A,
                    Command::Movement(MovementOrder::MoveUnit {
                        unit: id,
                        to: plot(11)
                    })
                )
                .is_ok(),
                allowed
            );
        }
    }
}

#[test]
fn trade_itinerary_crosses_sites_and_enters_the_foreign_capital_without_manual_steps() {
    for closed in [false, true] {
        let (mut sim, (_, destination, trader)) = scenario(&[MAJOR; 2], |w| {
            let route = super::trade::setup(w, 8);
            if closed {
                enforce(w, B);
            } else {
                w.set_open_borders(B, A, true);
            }
            w.place_camp(plot(4), 1);
            w.place_village(plot(5));
            route
        });
        route(&sim, trader, 3, false);
        super::trade::send(&mut sim, trader, destination);
        // Dispatch spends the first step. Later steps run on subsequent owner turn ends.
        sim.execute(A, Command::EndTurn).unwrap();
        for x in 3..=8 {
            if x > 3 {
                sim.execute(B, Command::ForceEndTurn).unwrap();
                sim.execute(A, Command::EndTurn).unwrap();
            }
            let s = sim.state();
            assert_eq!(s.units().get(trader).unwrap().plot, plot(x));
            assert_eq!(foreign(s, trader, B), x >= 7);
            assert!(s.board().has_camp(plot(4)));
            assert!(s.board().has_village(plot(5)));
        }
    }
}

#[test]
fn completing_or_boosting_early_empire_relocates_visitors_without_charging_moves() {
    let (r, ids) = stock_rules();
    for boost in [false, true] {
        let (sim, (unit, priest)) = scenario(&[MAJOR; 2], |w| {
            found(w, A, 2);
            found(w, B, 12);
            w.set_met(A, B);
            let mut p = w.player_mut(B).unwrap();
            let c = ids.c_early_empire;
            p.set_current_civic(Some(c));
            p.civic_progress_mut()[c.index()] = progression::scaled_research_cost(
                r.civic(c).cost,
                r.civic(c).era,
                c6_rules::Era::Ancient,
            ) - 1;
            let u = spawn(w, A, ids.warrior, 11);
            w.edit_unit(u, |u| u.fortified_turns = 2);
            (u, spawn(w, A, ids.missionary, 13))
        });
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        if boost {
            assert!(progression::boost_civic(r, &mut w, B, ids.c_early_empire));
        } else {
            assert_eq!(
                progression::credit_culture(r, &mut w, B, 1),
                Some(ids.c_early_empire)
            );
        }
        assert!(!foreign(&s, unit, B));
        assert!(foreign(&s, priest, B));
        let u = s.units().get(unit).unwrap();
        assert_eq!(u.fortified_turns, 0);
        assert_eq!(u.movement, u.movement_start);
    }
}

#[test]
fn bilateral_war_and_peace_move_guests_and_escorts_even_without_enforced_borders() {
    let ids = stock_rules().1;
    for peace in [false, true] {
        let (mut sim, (guard, worker, opponent, trader)) = scenario(&[MAJOR; 2], |w| {
            found(w, A, 3);
            found(w, B, 12);
            w.set_met(A, B);
            if peace {
                w.set_war(A, B, true);
                w.set_turn(12);
            }
            let guard = spawn(w, A, ids.warrior, 11);
            let worker = spawn(w, A, ids.builder, 11);
            w.link_escort(guard, worker);
            (
                guard,
                worker,
                spawn(w, B, ids.warrior, 4),
                spawn(w, A, ids.trader, 13),
            )
        });
        sim.execute(
            A,
            if peace {
                Command::Diplomacy(DiplomacyOrder::MakePeace { target: B })
            } else {
                Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B })
            },
        )
        .unwrap();
        if peace {
            super::pacts::accept_peace(&mut sim, A, B);
        }
        let s = sim.state();
        for (id, host) in [(guard, B), (worker, B), (opponent, A)] {
            assert!(!foreign(s, id, host));
            assert!(
                s.players()
                    .get(s.units().get(id).unwrap().owner)
                    .unwrap()
                    .discovered
                    .contains(s.units().get(id).unwrap().plot.index())
            );
        }
        assert_eq!(
            s.units().get(guard).unwrap().plot,
            s.units().get(worker).unwrap().plot
        );
        assert_eq!(
            s.escort_group(guard).members().collect::<Vec<_>>(),
            [guard, worker]
        );
        assert_eq!(s.units().get(trader).unwrap().plot, plot(13));
    }
}

#[test]
fn newly_placed_guest_reveals_the_western_exit_before_war() {
    for published in [false, true] {
        let (sim, id) = scenario(&[MAJOR; 2], |w| {
            found(w, A, 2);
            found(w, B, 12);
            w.set_met(A, B);
            let id = spawn(w, A, stock_rules().1.warrior, 11);
            if !published {
                diplomacy::apply_declare_war(w, A, B);
            }
            id
        });
        let mut state = sim.snapshot();
        if published {
            assert!(
                state
                    .players()
                    .get(A)
                    .unwrap()
                    .discovered
                    .contains(plot(10).index())
            );
            diplomacy::apply_declare_war(&mut state.world_mut(&mut DeltaLog::new()), A, B);
        }
        // Placement::Set updates sight before ExpelFromTerritory searches
        // the revealed alternatives. The west neighbor wins the distance tie.
        let guest = state.units().get(id).unwrap();
        assert_eq!(guest.plot, plot(10));
        assert_eq!(state.board().owner(guest.plot), None);
        assert_eq!(guest.movement, guest.movement_start);
    }
}

#[test]
fn stranded_guests_survive_diplomatic_expulsion_when_no_alternative_is_revealed() {
    for published in [false, true] {
        let (sim, id) = scenario(&[MAJOR; 2], |w| {
            // No home city or second scout to provide an alternative.
            let host = found(w, B, 12);
            let known: Vec<_> = w
                .state()
                .board()
                .geometry()
                .neighborhood(plot(11), 2)
                .collect();
            for site in known {
                w.claim_plot_for_city(host, site);
            }
            w.set_met(A, B);
            let id = spawn(w, A, stock_rules().1.warrior, 11);
            if !published {
                diplomacy::apply_declare_war(w, A, B);
            }
            id
        });
        let mut state = sim.snapshot();
        if published {
            diplomacy::apply_declare_war(&mut state.world_mut(&mut DeltaLog::new()), A, B);
        }
        assert!(state.is_at_war(A, B));
        assert_eq!(state.units().get(id).unwrap().plot, plot(11));
        assert_eq!(state.board().owner(plot(8)), None);
        assert!(
            !state
                .players()
                .get(A)
                .unwrap()
                .discovered
                .contains(plot(8).index())
        );
    }
}

#[test]
fn overlapping_grants_expel_only_on_final_directional_expiry() {
    let (mut sim, (u, v)) = scenario(&[MAJOR; 2], |w| {
        found(w, A, 3);
        found(w, B, 12);
        w.set_met(A, B);
        enforce(w, B);
        enforce(w, A);
        for (from, to, expires) in [(B, A, 11), (B, A, 12), (A, B, 15)] {
            w.add_deal(Deal {
                from,
                to,
                active: true,
                expires,
                terms: Terms {
                    give: Payment {
                        open_borders: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            });
        }
        (
            spawn(w, A, stock_rules().1.warrior, 11),
            spawn(w, B, stock_rules().1.warrior, 4),
        )
    });
    for turn in [11, 12, 15] {
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_turn(turn);
        diplomacy::deals::settle(&mut w, &mut vec![]);
        assert_eq!(foreign(&s, u, B), turn < 12);
        assert_eq!(foreign(&s, v, A), turn < 15);
        sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    }
}

#[test]
fn open_territory_does_not_authorize_a_garrison_in_a_foreign_capital() {
    let ids = stock_rules().1;
    for kind in [ids.warrior, ids.missionary, ids.trader] {
        let (sim, id) = scenario(&[MAJOR; 2], |w| {
            found(w, A, 2);
            found(w, B, 12);
            w.set_met(A, B);
            w.set_open_borders(B, A, true);
            spawn(w, A, kind, 11)
        });
        route(&sim, id, 12, false);
        assert!(
            sim.validate(
                A,
                &Command::Combat(CombatOrder::Attack {
                    attacker: id,
                    plot: plot(12),
                    mode: AttackMode::Melee
                })
            )
            .is_err()
        );
    }
}

#[test]
fn losing_suzerainty_expels_visitors_before_returning_the_levy() {
    let ids = stock_rules().1;
    let (mut sim, (guest, levy)) = scenario(&[MAJOR, MINOR, MAJOR], |w| {
        found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        enforce(w, B);
        for id in [A, C] {
            w.set_met(id, B);
            w.add_envoys(id, B, 2);
            w.player_mut(id).unwrap().set_envoys_available(1);
        }
        w.player_mut(A).unwrap().set_gold(100000);
        (spawn(w, A, ids.warrior, 10), spawn(w, B, ids.warrior, 13))
    });
    route(&sim, guest, 11, false);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: B }),
    )
    .unwrap();
    assert!(sim.state().diplomacy().has_open_borders(B, A));
    route(&sim, guest, 11, true);
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: guest,
            to: plot(11),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: B }),
    )
    .unwrap();
    sim = reload(&sim, C, 2);
    sim.execute(
        C,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: B }),
    )
    .unwrap();
    assert!(!sim.state().diplomacy().has_open_borders(B, A));
    assert!(!foreign(sim.state(), guest, B));
    assert!(sim.state().units().get(levy).is_none());
    let levy = *sim.state().players().get(B).unwrap().units.last().unwrap();
    assert!(!foreign(sim.state(), levy, B));
    assert_eq!(sim.state().units().get(levy).unwrap().owner, B);
}

#[test]
fn gunboat_diplomacy_and_music_censorship_change_entry_and_force_an_immediate_move() {
    let (r, ids) = stock_rules();
    for ban in [false, true] {
        let card = r
            .policies
            .iter()
            .find(|card| {
                card.key
                    == if ban {
                        "music_censorship"
                    } else {
                        "gunboat_diplomacy"
                    }
            })
            .unwrap();
        let (mut sim, unit) = scenario(&[MAJOR, MINOR, MAJOR], |w| {
            found(w, C, 20);
            found(w, A, 2);
            found(w, B, 12);
            w.set_met(A, B);
            enforce(w, A);
            enforce(w, B);
            let mut p = w.player_mut(A).unwrap();
            p.set_government(
                r.governments
                    .iter()
                    .find(|g| g.key == "democracy")
                    .unwrap()
                    .kind,
            );
            p.insert_civic(card.prereq_civic.unwrap());
            p.set_gold(1_000_000);
            if ban {
                spawn(
                    w,
                    B,
                    r.units.iter().find(|d| d.key == "rock_band").unwrap().kind,
                    3,
                )
            } else {
                spawn(w, A, ids.warrior, 10)
            }
        });
        if !ban {
            route(&sim, unit, 11, false);
        }
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::SetPolicies {
                policies: vec![card.kind],
            }),
        )
        .unwrap();
        if ban {
            assert!(!foreign(sim.state(), unit, A));
        } else {
            route(&sim, unit, 11, true);
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) }),
            )
            .unwrap();
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::SetPolicies { policies: vec![] }),
            )
            .unwrap();
            assert!(!foreign(sim.state(), unit, B));
        }
    }
}

#[test]
fn negotiated_transfer_excludes_third_parties_and_removes_unplaceable_guests() {
    use c6_sim::diplomacy::deals::Order::{Accept, Offer};
    use c6_state::diplomacy::{CitySettlement, WarCause};
    let ids = stock_rules().1;
    // A friendship lifts only the return-specific prohibition. The
    // recipient can still enforce borders unless a separate grant exists.
    for (stranded, friend, closed, access) in [
        (false, false, false, false),
        (true, false, false, false),
        (true, true, false, false),
        (true, true, true, false),
        (true, true, true, true),
        (true, false, true, true),
    ] {
        let (mut sim, (city, guest, priest)) = scenario(&[MAJOR; 3], |w| {
            found(w, A, 2);
            found(w, B, 6);
            found(w, C, 23);
            let city = found(w, A, 11);
            w.set_met(A, C);
            w.set_met(B, C);
            w.begin_war(A, B, WarCause::Formal);
            if friend {
                w.add_deal(Deal {
                    from: B,
                    to: C,
                    active: true,
                    expires: 30,
                    terms: Terms {
                        friendship: true,
                        ..Default::default()
                    },
                });
            }
            if closed {
                enforce(w, B);
            }
            if access {
                w.set_open_borders(B, C, true);
            }
            w.edit_city(city, |c| {
                c.occupied = true;
                c.owner_before_occupation = Some(B);
            });
            w.set_turn(11);
            w.set_terrain(plot(12), Terrain::Coast, false);
            if !stranded {
                w.set_terrain(plot(13), Terrain::Coast, false);
            }
            let galley = stock_rules()
                .0
                .units
                .iter()
                .find(|u| u.key == "galley")
                .unwrap()
                .kind;
            (
                city,
                spawn(w, C, galley, 12),
                spawn(w, C, ids.missionary, 10),
            )
        });
        let mut terms = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .peace_terms(B)
            .unwrap();
        terms.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
        sim.execute(A, Command::Deal(Offer { to: B, terms }))
            .unwrap();
        let mut sim = reload(&sim, B, 12);
        sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
        assert_eq!(sim.state().cities().get(city).unwrap().owner, B);
        let tolerated = friend && (!closed || access);
        assert_eq!(
            sim.state().units().get(guest).is_none(),
            stranded && !tolerated
        );
        if tolerated {
            assert_eq!(sim.state().units().get(guest).unwrap().plot, plot(12));
        }
        if !stranded {
            assert!(!foreign(sim.state(), guest, B));
        }
        assert!(foreign(sim.state(), priest, B));
    }
}

#[test]
fn observed_search_uses_the_last_known_owner_when_hidden_land_changes_hands() {
    use c6_sim::movement::{NavView, route};
    let (r, ids) = stock_rules();
    let (sim, unit) = scenario(&[MAJOR; 2], |w| {
        found(w, A, 2);
        w.set_met(A, B);
        spawn(w, A, ids.warrior, 8)
    });
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, plot(11));
    w.remember_plot(A, plot(11), m);
    found(&mut w, B, 12);
    enforce(&mut w, B);
    assert!(
        !state
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(11).index())
    );
    let mut rt = SimRuntime::rebuild(&state);
    for _ in 0..2 {
        assert!(
            route(
                r,
                &state,
                &mut rt,
                unit,
                plot(11),
                NavView::Observed(A),
                100
            )
            .is_some()
        );
        assert!(route(r, &state, &mut rt, unit, plot(11), NavView::Actual, 100).is_none());
    }
}

#[test]
fn early_empire_respects_the_permanent_hostility_of_barbarians() {
    let (r, ids) = stock_rules();
    let (sim, unit) = scenario(&[MAJOR, PlayerKind::Barbarian], |w| {
        found(w, A, 2);
        let mut p = w.player_mut(A).unwrap();
        p.set_current_civic(Some(ids.c_early_empire));
        spawn(w, B, ids.warrior, 3)
    });
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    assert_eq!(
        progression::credit_culture(r, &mut w, A, 10000),
        Some(ids.c_early_empire)
    );
    assert_eq!(state.units().get(unit).unwrap().plot, plot(3));
    assert!(c6_sim::movement::can_enter_territory(&state, B, Some(A)));
}

#[test]
fn settlement_checks_the_religious_layer_at_the_completed_city_center() {
    let ids = stock_rules().1;
    for stranded in [false, true] {
        let (mut sim, (settler, priest)) = scenario(&[MAJOR; 2], |w| {
            found(w, B, 22);
            let settler = spawn(w, A, ids.settler, 5);
            let priest = spawn(w, B, ids.missionary, 5);
            w.edit_unit(priest, |u| u.standing_order = StandingOrder::Sleep);
            if stranded {
                for p in w
                    .state()
                    .board()
                    .geometry()
                    .in_radius(plot(5), 10)
                    .skip(1)
                    .map(|(p, _)| p)
                    .collect::<Vec<_>>()
                {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            (settler, priest)
        });
        sim.execute(
            A,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: "Frontier".into(),
            }),
        )
        .unwrap();
        let u = sim.state().units().get(priest);
        assert_eq!(u.is_none(), stranded);
        if let Some(u) = u {
            assert_eq!(sim.state().board().geometry().distance(u.plot, plot(5)), 1);
            assert_eq!(u.standing_order, StandingOrder::None);
            assert_eq!(u.movement, u.movement_start);
        }
    }
}

#[test]
fn declaration_and_peace_use_the_first_invalid_member_and_wake_the_visitor() {
    let (r, ids) = stock_rules();
    for peace in [false, true] {
        let (mut sim, (guard, ship)) = scenario(&[MAJOR; 2], |w| {
            found(w, A, 2);
            found(w, B, 10);
            w.set_met(A, B);
            if peace {
                w.set_war(A, B, true);
                w.set_turn(12);
            }
            w.player_mut(A).unwrap().insert_tech(r.embark_tech.unwrap());
            w.set_terrain(plot(11), Terrain::Coast, false);
            let guard = spawn(w, A, ids.warrior, 11);
            w.edit_unit(guard, |u| {
                u.embarked = true;
                u.standing_order = StandingOrder::Sleep;
            });
            let ship = spawn(w, A, ids.galley, 11);
            w.link_escort(guard, ship);
            (guard, ship)
        });
        let cmd = if peace {
            DiplomacyOrder::MakePeace { target: B }
        } else {
            DiplomacyOrder::DeclareWar { target: B }
        };
        sim.execute(A, Command::Diplomacy(cmd)).unwrap();
        if peace {
            super::pacts::accept_peace(&mut sim, A, B);
        }
        let s = sim.state();
        assert!(!foreign(s, guard, B));
        assert_eq!(s.units().get(ship).unwrap().plot, plot(11));
        let u = s.units().get(guard).unwrap();
        assert!(!u.embarked);
        assert_eq!(u.standing_order, StandingOrder::None);
        assert_eq!(s.formation_plot(s.units().get(ship).unwrap()), u.plot);
        assert_eq!(
            s.escort_group(guard).members().collect::<Vec<_>>(),
            [guard, ship]
        );
    }
}

#[test]
fn usurpation_notice_is_private_dismissible_and_expires_at_the_global_turn() {
    let (sim, ()) = scenario(&[MAJOR, MINOR, MAJOR], |w| {
        found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        w.player_mut(A)
            .unwrap()
            .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
        for id in [A, C] {
            w.set_met(id, B);
            w.add_envoys(id, B, 2);
            w.player_mut(id).unwrap().set_envoys_available(3);
        }
    });
    let send = Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: B });
    let dismiss = Command::Diplomacy(DiplomacyOrder::DismissUsurpation {
        city_state: B,
        location: Some(plot(12)),
    });
    let mut sim = reload(&sim, A, 10);
    for _ in 0..2 {
        sim.execute(A, send.clone()).unwrap();
        sim = reload(&sim, C, 10);
        sim.execute(C, send.clone()).unwrap();
        assert_eq!(
            PlayerView::from_simulator(&sim, C)
                .unwrap()
                .usurpation_notices()
                .count(),
            0
        );
        assert!(sim.validate(C, &dismiss).is_err());
        sim = reload(&sim, A, 10);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .usurpation_notices()
                .eq([(B, Some(plot(12)))])
        );
    }
    assert_eq!(reload(&sim, A, 11).state().usurpation_notices(A).count(), 0);
    sim.execute(A, dismiss.clone()).unwrap();
    assert!(sim.validate(A, &dismiss).is_err());
    sim.execute(A, send.clone()).unwrap();
    let mut sim = reload(&sim, C, 10);
    sim.execute(C, send).unwrap();
    assert_eq!(sim.state().usurpation_notices(A).count(), 1);
}

#[test]
fn usurpation_notice_on_defeat_uses_the_surviving_capital_if_any() {
    for defeated in [A, B] {
        let (sim, ()) = scenario(&[MAJOR, MINOR, MAJOR], |w| {
            found(w, A, 2);
            found(w, B, 12);
            found(w, C, 20);
            w.player_mut(A)
                .unwrap()
                .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
            w.set_met(A, B);
            w.add_envoys(A, B, 3);
        });
        let mut state = sim.snapshot();
        let city = state.players().get(defeated).unwrap().capital;
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.remove_city(city).unwrap();
        lifecycle::reconcile_defeats(stock_rules().0, &mut w);
        assert!(
            w.state()
                .usurpation_notices(A)
                .eq([(B, (defeated == A).then_some(plot(12)))])
        );
    }
}
