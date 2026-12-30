use super::*;
use c6_core::ReligionId;
use c6_core::{BeliefId, UnitKind};
use c6_sim::combat::occupation::Action as Occupation;
use c6_sim::{CombatOrder, MovementOrder};

pub(super) fn religion(w: &mut WorldMut<'_>, owner: PlayerId, holy_city: CityId) -> ReligionId {
    w.insert_religion(c6_sim::state::Religion {
        id: ReligionId::NONE,
        founder: owner,
        holy_city,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    })
}

#[test]
fn a_primary_unit_only_captures_the_builder_in_a_mixed_stack() {
    let (mut sim, (unit, stack)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_war(A, B, true);
        let unit = spawn(w, A, UnitKind::Warrior, 9);
        let stack = [
            UnitKind::Builder,
            UnitKind::Trader,
            UnitKind::Missionary,
            UnitKind::Spy,
        ]
        .map(|k| spawn(w, B, k, 10));
        (unit, stack)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.can_step(unit, plot(10)));
    assert!(
        v.spatial_queries(Default::default())
            .reach(unit, 1)
            .iter()
            .any(|a| a.plot == plot(10) && a.can_stop)
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) }),
    )
    .unwrap();
    assert!(sim.state().units().get(stack[0]).is_none());
    let replacement = *sim.state().players().get(A).unwrap().units.last().unwrap();
    assert_eq!(sim.state().captured_from(replacement), Some(B));
    assert_eq!(
        sim.state().units().get(replacement).unwrap().kind,
        UnitKind::Builder
    );
    for &id in &stack[1..] {
        assert_eq!(sim.state().units().get(id).unwrap().owner, B);
    }
}

#[test]
fn separate_civilian_layers_stack_but_do_not_swap_or_form_escorts() {
    for kind in [UnitKind::Trader, UnitKind::Spy, UnitKind::Missionary] {
        let (mut sim, (builder, other, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 20);
            (
                spawn(w, A, UnitKind::Builder, 9),
                spawn(w, A, kind, 10),
                spawn(w, A, UnitKind::Warrior, 10),
            )
        });
        assert!(
            sim.validate(
                A,
                &Command::Movement(MovementOrder::SwapUnits {
                    first: builder,
                    second: other
                })
            )
            .is_err()
        );
        assert!(!c6_sim::movement::can_escort(
            sim.rules(),
            sim.state(),
            A,
            guard,
            other
        ));
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(
            v.spatial_queries(Default::default())
                .route(builder, plot(10))
                .is_some()
        );
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: builder,
                to: plot(10),
            }),
        )
        .unwrap();
    }
}

#[test]
fn religious_control_depends_on_faith_even_at_peace_and_ignores_military_units() {
    for (kind, same, war, stops) in [
        (UnitKind::Apostle, false, false, true),
        (UnitKind::Missionary, true, true, false),
        (UnitKind::Warrior, false, true, false),
    ] {
        let (mut sim, mover) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 20);
            let first = religion(w, A, home);
            let second = religion(w, B, away);
            if war {
                w.set_war(A, B, true);
            }
            let mover = spawn(w, A, UnitKind::Missionary, 9);
            let source = spawn(w, B, kind, 11);
            w.edit_unit(mover, |u| u.religion = Some(first));
            if kind != UnitKind::Warrior {
                w.edit_unit(source, |u| {
                    u.religion = Some(if same { first } else { second })
                });
            }
            mover
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries(Default::default());
        let a = q
            .reach(mover, 1)
            .iter()
            .find(|a| a.plot == plot(10))
            .unwrap();
        assert_eq!(a.remaining.is_zero(), stops);
        let expected = a.remaining;
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: mover,
                to: plot(10),
            }),
        )
        .unwrap();
        assert_eq!(sim.state().units().get(mover).unwrap().movement, expected);
    }
}

fn pressure(s: &GameState, id: CityId, faith: ReligionId) -> i32 {
    s.cities().get(id).unwrap().pressure_q8(faith) / 256
}

#[test]
fn condemnation_removes_125_pressure_within_six_hexes_without_spreading_a_winner() {
    let rules = stock_rules();
    for protected in [false, true] {
        let (mut sim, (unit, victim, faith, own, near, far)) =
            scenario(&[PlayerKind::Major; 2], |w| {
                let home = found(w, A, 2);
                let near = found(w, B, 16);
                let far = found(w, B, 21);
                let own = religion(w, A, home);
                let faith = religion(w, B, near);
                if protected {
                    let enhancer = rules
                        .beliefs
                        .iter()
                        .find(|b| b.key == "monastic_isolation")
                        .unwrap()
                        .id;
                    w.edit_religion(faith, |r| r.enhancer = Some(enhancer));
                }
                // Prevent a tied conversion at home ending the match before condemnation.
                w.edit_city(home, |c| c.add_religion_pressure(own, 50));
                for city in [home, near, far] {
                    w.edit_city(city, |c| c.add_religion_pressure(faith, 200));
                }
                w.set_war(A, B, true);
                let victim = spawn(w, B, UnitKind::Missionary, 10);
                w.edit_unit(victim, |u| u.religion = Some(faith));
                (
                    spawn(w, A, UnitKind::Warrior, 9),
                    victim,
                    faith,
                    own,
                    near,
                    far,
                )
            });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) }),
        )
        .unwrap();
        assert!(sim.state().units().get(victim).is_some());
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.can_occupy(unit, Occupation::Condemn));
        assert!(!v.can_occupy(unit, Occupation::Plunder));
        let initial = pressure(sim.state(), near, faith);
        assert_eq!(initial, 400); // One citizen at founding contributed 200.
        sim.execute(
            A,
            Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn)),
        )
        .unwrap();
        assert!(sim.state().units().get(victim).is_none());
        let u = sim.state().units().get(unit).unwrap();
        assert!(u.movement.is_zero() && u.acted_this_turn);
        assert_eq!(
            pressure(sim.state(), near, faith),
            if protected { initial } else { initial - 125 }
        );
        assert_eq!(pressure(sim.state(), near, own), 0);
        assert_eq!(pressure(sim.state(), far, faith), 200);
    }
}

#[test]
fn condemnation_respects_the_founder_war_and_world_religion_ballot() {
    use c6_sim::state::congress::{Resolution, Target, Vote};
    let (mut sim, (unit, own, foreign, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 19);
        let mine = religion(w, A, home);
        let faith = religion(w, B, away);
        let own = spawn(w, B, UnitKind::Apostle, 9);
        let foreign = spawn(w, B, UnitKind::Missionary, 9);
        w.edit_unit(own, |u| u.religion = Some(mine));
        w.edit_unit(foreign, |u| u.religion = Some(faith));
        w.set_world_era(c6_rules::Era::Medieval);
        w.edit_congress(|edit_congress| {
            edit_congress
                .agenda
                .push(c6_sim::state::congress::Issue::WorldReligion)
        });
        (spawn(w, A, UnitKind::Warrior, 9), own, foreign, faith)
    });
    let cmd = Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn));
    let before = sim.snapshot();
    assert!(sim.execute(A, cmd.clone()).is_err());
    assert_eq!(sim.state(), &before);
    let vote = |id| {
        Command::Vote(Vote {
            choice: Resolution {
                target: Target::Religion(id),
                support: false,
            },
            votes: 1,
        })
    };
    assert!(sim.validate(A, &vote(ReligionId::NONE)).is_err());
    sim.execute(A, vote(faith)).unwrap();
    sim.execute(B, vote(faith)).unwrap();
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    let before = sim.state().players().get(A).unwrap().diplomatic_favor;
    sim.execute(A, cmd).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().diplomatic_favor,
        before + 25
    );
    assert!(sim.state().units().get(foreign).is_none());
    assert!(sim.state().units().get(own).is_some());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state.world_mut(&mut context).set_war(A, B, true);
    state
        .world_mut(&mut context)
        .edit_unit(unit, |u| u.movement = MovementPoints::ONE);
    let sim = Simulator::from_snapshot(state);
    assert!(
        sim.validate(
            A,
            &Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn))
        )
        .is_err()
    );
}

#[test]
fn plunder_uses_both_route_ends_and_applies_policy_after_the_minimum() {
    let r = stock_rules();
    use c6_rules::GameSpeed::*;
    for (speed, card, expected) in [
        (Online, "total_war", 75),
        (Quick, "letters_of_marque", 100),
        (Standard, "raid", 70),
        (Standard, "total_war", 105),
        (Standard, "letters_of_marque", 140),
        (Epic, "raid", 105),
        (Marathon, "raid", 210),
    ] {
        let (mut sim, (unit, trader)) = scenario_at_speed(&[PlayerKind::Major; 3], speed, |w| {
            found(w, A, 2);
            let origin = found(w, B, 7);
            let destination = found(w, C, 19);
            w.edit_player_facts(C, |facts| facts.leader = Some(c6_rules::Leader::Wilhelmina));
            w.edit_player(A, |player| {
                player
                    .active_policies_mut()
                    .push(r.policies.iter().find(|d| d.key == card).unwrap().kind)
            });
            w.set_war(A, B, true);
            let trader = spawn(w, B, UnitKind::Trader, 10);
            w.add_trade_route(c6_sim::state::TradeRoute {
                owner: B,
                origin,
                destination,
                trader_unit: trader,
                path: Vec::new(),
                started_turn: 1,
                turns_remaining: 2,
            });
            (spawn(w, A, UnitKind::Warrior, 9), trader)
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) }),
        )
        .unwrap();
        assert_eq!(sim.state().units().get(trader).unwrap().owner, B);
        assert_eq!(sim.state().trade_routes().len(), 1);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_occupy(unit, Occupation::Plunder)
        );
        sim.execute(
            A,
            Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder)),
        )
        .unwrap();
        // The two endpoints are worth 7 gold per turn, floored at 50 gold per plunder.
        assert_eq!(sim.state().players().get(A).unwrap().gold, expected * 100);
        assert!(sim.state().trade_routes().is_empty());
        assert!(sim.state().units().get(trader).is_none());
        assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
    }
}

#[test]
fn plunder_checks_domain_and_four_hex_guard_radius_and_spares_neutral_traders() {
    let r = stock_rules();
    for (key, x, protected) in [
        ("mali_mandekalu_cavalry", 14, true),
        ("mali_mandekalu_cavalry", 15, false),
        ("phoenicia_bireme", 14, false),
    ] {
        let (mut sim, (unit, neutral)) = scenario(&[PlayerKind::Major; 3], |w| {
            found(w, A, 2);
            found(w, B, 19);
            found(w, C, 23);
            w.set_war(A, B, true);
            spawn(w, B, r.units.iter().find(|d| d.key == key).unwrap().kind, x);
            spawn(w, B, UnitKind::Trader, 10);
            (
                spawn(w, A, UnitKind::Warrior, 10),
                spawn(w, C, UnitKind::Trader, 10),
            )
        });
        let before = sim.snapshot();
        let result = sim.execute(
            A,
            Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder)),
        );
        assert_eq!(result.is_err(), protected);
        if protected {
            assert_eq!(sim.state(), &before);
        } else {
            assert_eq!(sim.state().players().get(A).unwrap().gold, 5000);
        }
        assert_eq!(sim.state().units().get(neutral).unwrap().owner, C);
    }
}

#[test]
fn world_religion_support_boosts_units_by_carried_faith_and_expires() {
    use c6_sim::diplomacy::congress::advance;
    use c6_sim::state::congress::{Resolution, Target, Vote};
    let (mut sim, (attacker, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 19);
        let first = religion(w, A, home);
        let second = religion(w, B, away);
        let attacker = spawn(w, A, UnitKind::Apostle, 8);
        let defender = spawn(w, B, UnitKind::Missionary, 9);
        w.edit_unit(attacker, |u| u.religion = Some(second));
        w.edit_unit(defender, |u| u.religion = Some(first));
        w.set_world_era(c6_rules::Era::Industrial);
        w.edit_congress(|edit_congress| {
            edit_congress
                .agenda
                .push(c6_sim::state::congress::Issue::WorldReligion)
        });
        (attacker, second)
    });
    let forecast = |sim: &Simulator| {
        let view = PlayerView::from_simulator(sim, A).unwrap();
        let f = view.iter_legal_attacks(attacker).next().unwrap().forecast;
        (f.attacker_strength, f.defender_strength)
    };
    let (a, b) = forecast(&sim);
    for actor in [A, B] {
        sim.execute(
            actor,
            Command::Vote(Vote {
                choice: Resolution {
                    target: Target::Religion(faith),
                    support: true,
                },
                votes: 1,
            }),
        )
        .unwrap();
    }
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    assert_eq!(
        forecast(&Simulator::from_snapshot(state.clone())),
        (a + 10, b)
    );
    let mut w = state.world_mut(&mut context);
    w.set_world_era(c6_rules::Era::Modern);
    w.set_turn(31);
    advance(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(forecast(&sim), (a + 10, b));
    super::congress::finish(&mut sim);
    assert_eq!(forecast(&sim), (a, b));
}

#[test]
fn concealed_guard_location_is_not_disclosed_by_target_selection_but_still_protects_at_sea() {
    let r = stock_rules();
    let bireme = r
        .units
        .iter()
        .find(|d| d.key == "phoenicia_bireme")
        .unwrap()
        .kind;
    let (mut sim, (ship, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let origin = found(w, B, 17);
        let destination = found(w, B, 22);
        w.set_war(A, B, true);
        for x in 9..=14 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let trader = spawn(w, B, UnitKind::Trader, 10);
        w.edit_unit(trader, |u| u.embarked = true);
        w.add_trade_route(c6_sim::state::TradeRoute {
            owner: B,
            origin,
            destination,
            trader_unit: trader,
            path: Vec::new(),
            started_turn: 1,
            turns_remaining: 4,
        });
        spawn(w, B, bireme, 14);
        (spawn(w, A, UnitKind::Galley, 9), trader)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.is_visible(plot(14)));
    assert!(v.visible_occupation_target(trader).is_some());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: ship,
            to: plot(10),
        }),
    )
    .unwrap();
    let before = sim.snapshot();
    assert!(
        sim.execute(
            A,
            Command::Combat(CombatOrder::Occupy(ship, Occupation::Plunder))
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);
}
