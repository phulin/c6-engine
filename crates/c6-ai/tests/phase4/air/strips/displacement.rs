use super::super::super::pacts::reload;
use super::*;
use c6_core::{ImprovementKind, UnitKind};
const MAJOR: PlayerKind = PlayerKind::Major;
fn declare(sim: &mut Simulator) {
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
}

#[test]
fn each_ship_searches_the_map_revealed_by_earlier_expulsions() {
    let (mut sim, (first, next)) = scenario(&[MAJOR; 2], |w| {
        found(w, A, 2);
        found(w, B, 12);
        w.set_met(A, B);
        for x in [8, 10, 11] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let vacancy = spawn(w, A, UnitKind::Warrior, 2);
        let next = spawn(w, A, UnitKind::Galley, 11);
        w.remove_unit(vacancy);
        (spawn(w, A, UnitKind::Galley, 11), next)
    });
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .discovered
            .contains(plot(8).index())
    );
    let mut resumed = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    declare(&mut sim);
    declare(&mut resumed);
    assert_eq!(sim.state(), resumed.state());
    let s = sim.state();
    assert_eq!(s.units().get(first).unwrap().plot, plot(10));
    assert_eq!(s.units().get(next).unwrap().plot, plot(8));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(8))
    );
}

#[test]
fn embark_clamps_the_horseman_but_does_not_refresh_his_escort() {
    let r = stock_rules();
    let (mut sim, (horse, ram, builder)) = scenario(&[MAJOR; 2], |w| {
        found(w, A, 1);
        found(w, B, 15);
        w.set_met(A, B);
        w.player_mut(A).unwrap().insert_tech(r.embark_tech.unwrap());
        for p in w
            .state()
            .board()
            .geometry()
            .neighborhood(plot(14), 2)
            .skip(1)
            .collect::<Vec<_>>()
        {
            if p != plot(15) && p != plot(13) {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        w.set_terrain(plot(13), Terrain::Coast, false);
        let horse = spawn(w, A, UnitKind::Horseman, 14);
        let ram = spawn(w, A, UnitKind::BatteringRam, 14);
        let builder = spawn(w, A, UnitKind::Builder, 14);
        w.link_escort(horse, ram);
        w.link_escort(horse, builder);
        w.edit_unit(ram, |u| u.movement = MovementPoints::from_whole(1));
        w.edit_unit(builder, |u| u.movement = MovementPoints::ZERO);
        (horse, ram, builder)
    });
    declare(&mut sim);
    let s = sim.state();
    assert_eq!(
        s.escort_group(horse).members().collect::<Vec<_>>(),
        [horse, ram, builder]
    );
    for (id, moves) in [(horse, 2), (ram, 1), (builder, 0)] {
        let u = s.units().get(id).unwrap();
        assert_eq!(u.plot, plot(13));
        assert!(u.embarked);
        assert_eq!(u.movement, MovementPoints::from_whole(moves));
        assert!(!u.has_moved);
    }
}

fn disabled(w: &mut WorldMut<'_>, x: u32) -> UnitId {
    let id = station(w, B, x);
    w.set_improvement_pillaged(plot(x), true);
    id
}

#[test]
fn received_city_enters_the_recipients_local_district_list() {
    let (sim, (fighter, home, gift)) = scenario(&[MAJOR; 2], |w| {
        let a = found(w, A, 1);
        open_turn(w, a);
        let gift = found(w, A, 6);
        let home = found(w, B, 15);
        w.transfer_city(gift, B);
        (disabled(w, 10), home, gift)
    });
    let mut sim = reload(&sim, A, 4);
    let s = sim.state();
    let order = s
        .players()
        .get(B)
        .unwrap()
        .districts_in_slot_order()
        .map(|id| s.districts().get(id).unwrap().city)
        .collect::<Vec<_>>();
    assert_eq!(order, [home, gift]);
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(
        sim.state().flight(fighter).unwrap().base,
        Base::Center(home)
    );
}

#[test]
fn disabled_base_considers_carrier_slots_then_airstrips_in_ring_order() {
    for carriers in [true, false] {
        let (mut sim, (fighter, target, parked)) = scenario(&[MAJOR; 2], |w| {
            let a = found(w, A, 1);
            open_turn(w, a);
            let b = found(w, B, 18);
            // Pay for both aircraft and ships so opening bankruptcy cannot
            // disband the fighter holding the only district slot.
            w.player_mut(B).unwrap().set_gold(50_000);
            let parked = spawn(w, B, UnitKind::Fighter, 18);
            w.base_aircraft(parked, Base::Center(b));
            let fighter = disabled(w, 11);
            w.set_improvement_by(plot(8), ImprovementKind::Airstrip, Some(B));
            w.set_improvement_by(plot(12), ImprovementKind::Airstrip, Some(B));
            let target = if carriers {
                for x in [9, 14] {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
                let vacancy = spawn(w, B, UnitKind::Galley, 9);
                spawn(w, B, UnitKind::AircraftCarrier, 14);
                w.remove_unit(vacancy);
                Base::Carrier(spawn(w, B, UnitKind::AircraftCarrier, 9))
            } else {
                Base::Airstrip(plot(12))
            };
            (fighter, target, parked)
        });
        sim.execute(A, Command::EndTurn).unwrap();
        assert!(sim.state().flight(parked).is_some());
        assert_eq!(sim.state().flight(fighter).unwrap().base, target);
    }
}

#[test]
fn rebase_appends_to_the_parent_and_only_the_first_child_gets_the_last_slot() {
    let (mut sim, (early, late, home)) = scenario(&[MAJOR; 2], |w| {
        let a = found(w, A, 1);
        open_turn(w, a);
        let home = found(w, B, 18);
        let early = disabled(w, 9);
        let late = disabled(w, 11);
        w.move_unit(early, plot(11));
        w.base_aircraft(early, Base::Airstrip(plot(11)));
        w.patrol(late, Some(plot(12)));
        (early, late, home)
    });
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.state().flight(late).unwrap().base, Base::Center(home));
    assert!(sim.state().units().get(early).is_none());
    assert!(sim.state().flight(early).is_none());
}

#[test]
fn a_stranded_carrier_cannot_receive_a_patrol_at_an_illegal_location() {
    let (mut sim, (city, carrier, plane)) = scenario(&[MAJOR; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 16);
        w.player_mut(A)
            .unwrap()
            .insert_civic(c6_core::CivicKind::EarlyEmpire);
        w.player_mut(A).unwrap().set_gold(50000);
        w.set_terrain(plot(3), Terrain::Coast, false);
        let carrier = spawn(w, B, UnitKind::AircraftCarrier, 3);
        let plane = spawn(w, B, UnitKind::Fighter, 3);
        w.base_aircraft(plane, Base::Carrier(carrier));
        w.patrol(plane, Some(plot(4)));
        (city, carrier, plane)
    });
    sim.execute(
        A,
        Command::City(CityOrder::PurchasePlot {
            city,
            plot: plot(4),
        }),
    )
    .unwrap();
    let s = sim.state();
    let f = s.flight(plane).unwrap();
    assert_eq!((f.base, f.patrol), (Base::Carrier(carrier), None));
    let u = s.units().get(plane).unwrap();
    assert_eq!(u.plot, plot(4));
    assert_eq!(u.movement, u.movement_start);
}

#[test]
fn razing_moves_only_the_ship_and_counts_peaceful_foreign_aircraft_against_the_limit() {
    for blocked in [false, true] {
        let (mut sim, (city, ship, guard)) = scenario(&[MAJOR; 3], |w| {
            found(w, A, 1);
            found(w, B, 16);
            let other = found(w, C, 12);
            w.set_terrain(plot(7), Terrain::Coast, false);
            let city = found(w, B, 6);
            w.transfer_city(city, A);
            w.set_war(A, B, true);
            w.set_pending_capture(Some(c6_sim::state::PendingCapture {
                city,
                previous_owner: B,
            }));
            if blocked {
                let plane = spawn(w, C, UnitKind::Fighter, 12);
                w.base_aircraft(plane, Base::Center(other));
                w.patrol(plane, Some(plot(7)));
            }
            let ship = spawn(w, A, UnitKind::Galley, 6);
            let guard = spawn(w, A, UnitKind::Warrior, 6);
            w.link_escort(ship, guard);
            w.edit_unit(ship, |u| u.fortified_turns = 2);
            (city, ship, guard)
        });
        sim.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Raze,
            }),
        )
        .unwrap();
        let s = sim.state();
        assert_eq!(s.units().get(guard).unwrap().plot, plot(6));
        if blocked {
            assert!(s.units().get(ship).is_none());
            assert_eq!(s.escort_group(guard).first(), guard);
        } else {
            let u = s.units().get(ship).unwrap();
            assert_eq!(u.plot, plot(7));
            assert_eq!(u.fortified_turns, 0);
            assert_eq!(s.escort_group(guard).first(), ship);
        }
    }
}

#[test]
fn diplomatic_placement_activates_the_exit_site_once_for_the_whole_group() {
    for (village, owner, host) in [(true, A, B), (true, B, A), (false, A, B)] {
        let (mut sim, guard) = scenario(&[MAJOR; 2], |w| {
            found(w, owner, 2);
            found(w, host, 15);
            w.set_met(A, B);
            for p in w.state().board().geometry().neighbors_raw(plot(14)) {
                if p != plot(15) && p != plot(13) {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            if village {
                w.place_village(plot(13));
            } else {
                w.place_camp(plot(13), 1);
            }
            let guard = spawn(w, owner, UnitKind::Warrior, 14);
            let partner = spawn(w, owner, UnitKind::Builder, 14);
            w.link_escort(guard, partner);
            guard
        });
        let report = sim
            .execute(
                A,
                Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
            )
            .unwrap();
        let s = sim.state();
        assert_eq!(s.units().get(guard).unwrap().plot, plot(13));
        assert!(!s.board().has_camp(plot(13)) && !s.board().has_goody(plot(13)));
        let rewards: Vec<_> = report
            .events
            .iter()
            .filter_map(|event| match event {
                GameEvent::VillageReward(v) => Some(v),
                _ => None,
            })
            .collect();
        if village && owner == A {
            assert_eq!(rewards.len(), 1);
            assert_eq!(rewards[0].player, owner);
            assert_eq!(
                rewards[0].trigger,
                c6_sim::state::reports::VillageTrigger::Unit(guard)
            );
        } else {
            // A declaration can expel the other player's escort. Their
            // selected reward and activating component are private.
            assert!(rewards.is_empty());
        }
        let event = if village {
            GameEvent::VillageClaimed {
                player: owner,
                plot: plot(13),
            }
        } else {
            GameEvent::CampCleared {
                player: owner,
                plot: plot(13),
            }
        };
        assert_eq!(report.events.iter().filter(|e| **e == event).count(), 1);
    }
}
