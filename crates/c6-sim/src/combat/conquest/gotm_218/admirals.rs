//! The final admiral award and a controlled tie using the same commanders.
use super::*;
use crate::progression::ages::military::Victory;
use crate::state::{MomentKey, great_people::Past};
use c6_core::{TechKind, UnitKind};
use c6_rules::great_people::individuals;

#[test]
fn gotm_218_jong_credits_nelson_with_an_earlier_admirals_aura() {
    let r = stock_rules();
    let [himerios, magellan, nelson] = ["himerios", "ferdinand_magellan", "horatio_nelson"]
        .map(|key| individuals().find(|(_, d)| d.key == key).unwrap().0);
    let jong = r
        .units
        .iter()
        .find(|d| d.key == "indonesian_jong")
        .unwrap()
        .kind;
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let p = PlotId::new;
    // The submitted placements include Nelson on the ship's tile. For
    // the tie control put him one tile away and recycle an earlier slot.
    for tie in [false, true] {
        let mut state = world_for_pair();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for plot in [2628, 2629, 2712, 2713] {
            w.set_terrain(p(plot), Terrain::Coast, false);
        }
        let spare = world::spawn_unit(&mut w, a, UnitKind::Builder, p(2544), None);
        for (person, turn, plot) in [
            (himerios, 101, 2712),
            (magellan, 121, 2628),
            (nelson, 138, if tie { 2713 } else { 2629 }),
        ] {
            if tie && person == nelson {
                w.remove_unit(spare);
            }
            let unit = world::spawn_unit(&mut w, a, UnitKind::GreatAdmiral, p(plot), None);
            w.edit_great_people(|g| {
                g.past.push(Past {
                    person,
                    turn,
                    cost: 0,
                    recipient: Some((a, unit)),
                })
            });
        }
        let ship = world::spawn_unit(&mut w, a, jong, p(2629), None);
        let target = world::spawn_unit(&mut w, b, UnitKind::Warrior, p(2627), None);
        let credit = MomentKey::CommanderVictory;
        // Himerios already scored on 114, Magellan on 131. Leave the
        // latter available only in the tie control.
        w.remember_moment(a, credit(himerios));
        if !tie {
            w.remember_moment(a, credit(magellan));
        }
        let state = w.state();
        let victory = || {
            Victory::new(
                state.units().get(ship).unwrap(),
                state.units().get(target).unwrap(),
            )
        };
        let first = victory();
        let second = victory();
        let score = |s: &GameState| s.players().get(a).unwrap().ages.era_score;
        let before = score(w.state());
        first.record(&mut w, ship);
        assert_eq!(score(w.state()), before + 2);
        assert!(w.state().history().contains(&(a, credit(nelson))));
        second.record(&mut w, ship);
        assert_eq!(score(w.state()), before + if tie { 4 } else { 2 });
        assert!(w.state().history().contains(&(a, credit(magellan))));
    }
}

#[test]
fn gotm_218_mathematics_and_the_listening_post_affect_different_jong_stats() {
    use crate::state::{
        espionage::{Mission, Spy, Station},
        intelligence::{CitizenId, Source},
    };
    use crate::{
        combat::{CombatTarget, evaluate_unit_strength},
        diplomacy::intelligence,
        espionage::{self, Order},
        movement,
    };
    use c6_core::MovementPoints as Mp;
    use c6_rules::AttackMode;

    let r = stock_rules();
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [a, b] = [0, 1].map(PlayerId::new);
    let p = PlotId::new;
    w.set_turn(140);
    w.set_active_player(a);
    w.set_met(a, b);
    let city = lifecycle::apply_found_city(&mut w, b, UnitId::NONE, p(2543), String::new());
    for owner in [a, b] {
        w.player_mut(owner).unwrap().insert_tech(TechKind::Printing);
    }
    // Use the T147 placements to compare the same unit with each modifier
    // switched on. The opponent and the shot are controlled.
    for plot in [2712, 2628, 3138] {
        w.set_terrain(p(plot), Terrain::Coast, false);
    }
    let admiral = world::spawn_unit(&mut w, a, UnitKind::GreatAdmiral, p(2712), None);
    let jong = r
        .units
        .iter()
        .find(|u| u.key == "indonesian_jong")
        .unwrap()
        .kind;
    let ship = world::spawn_unit(&mut w, a, jong, p(2712), None);
    let target = world::spawn_unit(&mut w, b, UnitKind::Galley, p(2628), None);
    let maximum = |s: &GameState, unit| movement::max_movement(r, s, unit);
    assert_eq!(maximum(w.state(), admiral), Mp::from_whole(4));
    assert_eq!(maximum(w.state(), ship), Mp::from_whole(5));
    crate::progression::grant_technology(&mut w, a, TechKind::Mathematics);
    assert_eq!(maximum(w.state(), admiral), Mp::from_whole(5));
    assert_eq!(maximum(w.state(), ship), Mp::from_whole(6));
    assert_eq!(
        w.state().units().get(ship).unwrap().movement,
        Mp::from_whole(5)
    );
    assert_eq!(maximum(w.state(), target), Mp::from_whole(3));
    let caravel = world::spawn_unit(&mut w, a, UnitKind::Caravel, p(3138), None);
    assert_eq!(maximum(w.state(), caravel), Mp::from_whole(5));
    assert_eq!(
        w.state().units().get(caravel).unwrap().movement,
        Mp::from_whole(4)
    );
    let himerios = individuals().find(|(_, d)| d.key == "himerios").unwrap().0;
    w.edit_great_people(|g| {
        g.past.push(Past {
            person: himerios,
            turn: 101,
            cost: 0,
            recipient: Some((a, admiral)),
        })
    });
    w.link_escort(ship, admiral);
    assert_eq!(maximum(w.state(), ship), Mp::from_whole(7));
    let strength = |s: &GameState| {
        evaluate_unit_strength(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            ship,
            true,
            AttackMode::Ranged,
            Some(CombatTarget::Unit(target)),
            p(2712),
            p(2628),
        )
    };
    let before = strength(w.state());
    w.set_turn(141);
    let name = Some(CitizenId(17));
    w.edit_spies(a, |agents| {
        agents.push(Some(Spy {
            citizen: name,
            station: Some(Station {
                city,
                owner: b,
                assignment: None,
            }),
            ..Default::default()
        }))
    });
    let listen = Order::Operate {
        spy: 0,
        mission: Mission::ListeningPost,
    };
    espionage::validate(r, w.state(), a, listen).unwrap();
    espionage::apply(&mut w, a, listen, &mut vec![]);
    assert_eq!(strength(w.state()), before + 3);
    intelligence::deactivate(&mut w, a);
    let contact = w.state().intelligence().contact(a, b).unwrap();
    assert_eq!(
        (
            contact.since,
            contact.level,
            contact.source,
            contact.citizen
        ),
        (141, 2, Some(Source::ListeningPost), name)
    );
    assert_eq!(intelligence::visibility(r, w.state(), b, a), 1);
    assert_eq!(maximum(w.state(), ship), Mp::from_whole(7));
}
