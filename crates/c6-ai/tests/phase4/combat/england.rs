use super::*;
use c6_core::{TechKind, UnitKind};
use c6_rules::MilitaryFormation::{Army, Corps, Single};
use c6_sim::combat::CapturePreview;

fn kind(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn battle(
    attacker: UnitKind,
    victim: UnitKind,
    enemy: PlayerKind,
    setup: impl FnOnce(&mut WorldMut<'_>, UnitId, UnitId),
) -> (Simulator, (UnitId, UnitId)) {
    scenario(&[PlayerKind::Major, enemy], |w| {
        found(w, A, 2);
        if enemy == PlayerKind::Major {
            found(w, B, 18);
        }
        w.set_war(A, B, true);
        for x in 5..=7 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let a = spawn(w, A, attacker, 5);
        let b = spawn(w, B, victim, 7);
        w.edit_unit(b, |u| u.hp = 1);
        setup(w, a, b);
        (a, b)
    })
}

fn fire(a: UnitId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker: a,
        mode: AttackMode::Ranged,
        plot: plot(7),
    })
}

fn preview(sim: &Simulator, a: UnitId) -> Option<CapturePreview> {
    PlayerView::from_simulator(sim, A)
        .unwrap()
        .iter_legal_attacks(a)
        .collect::<Vec<_>>()
        .into_iter()
        .find(|o| o.target_plot == plot(7) && o.mode == AttackMode::Ranged)
        .unwrap()
        .forecast
        .capture
}

#[test]
fn prize_ships_uses_the_strongest_weapon_against_melee_with_inclusive_stock_roll() {
    // A Sea Dog has 40 melee and 55 ranged, a Frigate has 45 melee and 55 ranged.
    for (attacker, defender, chance, roll, success) in [
        (Single, Single, 75, 75, true),
        (Single, Single, 75, 76, false),
        (Corps, Single, 100, 99, true),
        (Single, Corps, 50, 51, false),
        (Army, Army, 75, 75, true),
    ] {
        let frigate = kind("frigate");
        let (sim, (a, b)) = battle(
            kind("english_seadog"),
            frigate,
            PlayerKind::Major,
            |w, a, b| {
                w.edit_unit(a, |u| {
                    u.formation = attacker;
                    u.hp = 80;
                });
                w.edit_unit(b, |u| {
                    u.formation = defender;
                    u.xp = 35;
                    u.level = 1;
                });
                super::land_promotions::learn(w, b, "preparatory_fire");
                w.edit_unit_grants(b, |g| g.experience_percent = 50);
            },
        );
        let mut state = sim.snapshot();
        let seed = capture_seed(AttackMode::Ranged, roll);
        *state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .gameplay_rng() = seed;
        let mut sim = Simulator::from_snapshot(state);
        assert_eq!(
            preview(&sim, a),
            Some(CapturePreview {
                kind: frigate,
                chance
            })
        );
        assert_eq!(sim.state().rng().gameplay, seed);
        let mut expected = seed;
        expected.below(12);
        assert_eq!(expected.below(100), roll);
        sim.execute(A, fire(a)).unwrap();
        let saved = serde_json::to_vec(&sim.snapshot()).unwrap();
        let restored = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
        let s = restored.state();
        assert_eq!(s.rng().gameplay, expected);
        assert!(s.units().get(b).is_none());
        assert_eq!(s.units().get(a).unwrap().plot, plot(5));
        let prize = s.units().iter().find(|(_, u)| u.kind == frigate);
        assert_eq!(prize.is_some(), success);
        if let Some((id, u)) = prize {
            assert_ne!(id, b);
            assert_eq!(s.captured_from(id), Some(B));
            assert_eq!(
                (u.owner, u.plot, u.hp, u.level, u.xp),
                (A, plot(7), 25, 0, 0)
            );
            assert!(u.movement.is_zero() && u.acted_this_turn);
            assert_eq!(u.formation, Single);
            assert_eq!(u.promotions, Default::default());
            assert_eq!(s.unit_grants(id), Default::default());
        }
    }
}

#[test]
fn surviving_nau_charges_transfer_to_the_new_prize_without_its_owner_unlock() {
    let nau = kind("portuguese_nau");
    let (sim, (a, b)) = battle(kind("english_seadog"), nau, PlayerKind::Major, |w, _, b| {
        w.edit_unit(b, |u| u.charges = 1)
    });
    let mut s = sim.snapshot();
    *s.world_mut(&mut c6_sim::SimRuntime::setup()).gameplay_rng() =
        capture_seed(AttackMode::Ranged, 50);
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(A, fire(a)).unwrap();
    let s = sim.state();
    assert!(s.units().get(b).is_none());
    let (id, u) = s.units().iter().find(|(_, u)| u.kind == nau).unwrap();
    assert_eq!((u.owner, u.charges, s.captured_from(id)), (A, 1, Some(B)));
}

#[test]
fn no_prize_draw_for_other_raiders_barbarians_land_targets_escorts_or_survivors() {
    let sea_dog = kind("english_seadog");
    for (attacker, victim, enemy, escort, healthy) in [
        (
            kind("privateer"),
            UnitKind::Galley,
            PlayerKind::Major,
            false,
            false,
        ),
        (
            sea_dog,
            UnitKind::Galley,
            PlayerKind::Barbarian,
            false,
            false,
        ),
        (sea_dog, UnitKind::Warrior, PlayerKind::Major, false, false),
        (sea_dog, UnitKind::Galley, PlayerKind::Major, true, false),
        (sea_dog, kind("caravel"), PlayerKind::Major, false, true),
    ] {
        let (mut sim, (a, b)) = battle(attacker, victim, enemy, |w, a, b| {
            if victim == UnitKind::Warrior {
                w.set_terrain(plot(7), Terrain::Grassland, false);
            }
            if escort {
                w.player_facts_mut(A)
                    .unwrap()
                    .techs
                    .insert(TechKind::Shipbuilding.index());
                let builder = spawn(w, A, UnitKind::Builder, 5);
                w.edit_unit(builder, |u| u.embarked = true);
                w.link_escort(a, builder);
            }
            if healthy {
                w.edit_unit(b, |u| u.hp = 100);
            }
        });
        // The preview precedes CanAddUnit. An escort cannot take a distant prize.
        assert_eq!(
            preview(&sim, a),
            escort.then_some(CapturePreview {
                kind: UnitKind::Galley,
                chance: 100
            })
        );
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        sim.execute(A, fire(a)).unwrap();
        assert_eq!(sim.state().rng().gameplay, rng);
        assert_eq!(sim.state().units().get(b).is_some(), healthy);
        assert!(
            sim.state()
                .units()
                .iter()
                .all(|(id, _)| sim.state().captured_from(id).is_none())
        );
    }
}

#[test]
fn captured_ship_must_pass_the_new_owners_terrain_gate_without_alternate_placement() {
    for navigation in [false, true] {
        let (mut sim, (a, b)) = battle(
            kind("english_seadog"),
            UnitKind::Galley,
            PlayerKind::Major,
            |w, _, _| {
                w.player_facts_mut(B)
                    .unwrap()
                    .techs
                    .insert(TechKind::Cartography.index());
                if navigation {
                    w.player_facts_mut(A)
                        .unwrap()
                        .techs
                        .insert(TechKind::Cartography.index());
                }
                w.set_terrain(plot(7), Terrain::Ocean, false);
            },
        );
        assert_eq!(preview(&sim, a).unwrap().chance, 100);
        sim.execute(A, fire(a)).unwrap();
        assert!(sim.state().units().get(b).is_none());
        let prize = sim
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Galley);
        assert_eq!(prize.map(|(_, u)| u.plot), navigation.then_some(plot(7)));
    }
}

#[test]
fn naval_raiders_and_longships_ignore_control_in_search_and_execution() {
    let r = stock_rules();
    for def in r.units.iter().filter(|d| {
        d.promotion_class == c6_rules::UnitClass::NavalRaider
            || d.key == "norwegian_longship"
            || d.kind == UnitKind::Galley
    }) {
        let (mut sim, (a, _)) = battle(def.kind, UnitKind::Galley, PlayerKind::Major, |_, _, _| {});
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let mut query = view.spatial_queries(Default::default());
        let path = query.route(a, plot(6)).unwrap();
        let expected = if def.kind == UnitKind::Galley {
            MovementPoints::ZERO
        } else {
            MovementPoints::from_whole(u32::from(def.base_movement) - 1)
        };
        assert_eq!(path[0].remaining, expected, "{}", def.key);
        let action_balance = path[0].unit_remaining.unwrap();
        assert_eq!(
            action_balance,
            MovementPoints::from_whole(u32::from(def.base_movement) - 1)
        );
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: a,
                to: plot(6),
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().units().get(a).unwrap().movement,
            action_balance,
            "{}",
            def.key
        );
    }
}
