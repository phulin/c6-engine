use super::land_promotions::strength;
use super::*;
use c6_core::UnitKind;
use c6_rules::Leader;
use c6_sim::combat::CapturePreview;

fn kind(name: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == name)
        .unwrap()
        .kind
}

fn encounter(own: UnitKind, other: UnitKind) -> (Simulator, (UnitId, UnitId)) {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        w.set_war(A, B, true);
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::GenghisKhan));
        let a = spawn(w, A, own, 7);
        let b = spawn(w, B, other, 8);
        w.edit_unit(b, |u| u.hp = 1);
        (a, b)
    })
}

fn preview(sim: &Simulator, a: UnitId) -> Option<CapturePreview> {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    view.iter_legal_attacks(a)
        .collect::<Vec<_>>()
        .into_iter()
        .find(|o| o.target_plot == plot(8))
        .unwrap()
        .forecast
        .capture
}

#[test]
fn mongol_horde_compares_raw_weapon_strength_and_a_combat_prize_blocks_melee_advance() {
    let horse = UnitKind::Horseman;
    for (roll, captured) in [(50, true), (51, false)] {
        let (sim, (a, b)) = encounter(horse, horse);
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_gameplay_rng(capture_seed(AttackMode::Melee, roll));
        let mut sim = Simulator::from_snapshot(s);
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        rng.below(12);
        assert_eq!(rng.below(100), roll);
        assert_eq!(
            preview(&sim, a),
            Some(CapturePreview {
                kind: horse,
                chance: 50
            })
        );
        attack(&mut sim, a, 8);
        let s = sim.state();
        assert_eq!(s.rng().gameplay, rng);
        assert!(s.units().get(b).is_none());
        let winner = s.units().get(a).unwrap();
        assert_eq!(winner.plot, plot(if captured { 7 } else { 8 }));
        assert_eq!(winner.attacks_remaining, 0);
        let occupying: Vec<_> = s
            .units()
            .iter()
            .filter(|(_, u)| u.plot == plot(8))
            .collect();
        assert_eq!(occupying.len(), 1);
        let (id, u) = occupying[0];
        assert_eq!(s.captured_from(id), captured.then_some(B));
        if captured {
            assert_ne!(id, b);
            assert_eq!((u.kind, u.owner, u.hp, u.xp), (horse, A, 25, 0));
            assert!(u.movement.is_zero() && u.acted_this_turn);
        }
    }
}

#[test]
fn capture_accepts_more_ranged_defenders_than_attackers_and_uses_promotion_classes() {
    let keshig = kind("mongolian_keshig");
    let cart = kind("sumerian_war_cart");
    let archer = kind("scythian_horse_archer");
    for (own, other, can_capture) in [
        (UnitKind::Knight, UnitKind::Horseman, true),
        (UnitKind::Horseman, UnitKind::Knight, true),
        (UnitKind::Horseman, keshig, true),
        (UnitKind::Horseman, cart, true),
        (cart, UnitKind::Horseman, true),
        (keshig, archer, true),
        (keshig, UnitKind::Warrior, false),
        (archer, UnitKind::Horseman, false),
        (UnitKind::Archer, UnitKind::Horseman, false),
    ] {
        let (sim, (a, _)) = encounter(own, other);
        assert_eq!(
            preview(&sim, a).map(|p| p.kind),
            can_capture.then_some(other),
            "{own:?} vs {other:?}"
        );
    }
    let (mut sim, (a, b)) = encounter(keshig, archer);
    assert_eq!(preview(&sim, a).unwrap().chance, 100);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: a,
            mode: AttackMode::Ranged,
            plot: plot(8),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(b).is_none());
    let (id, u) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == archer)
        .unwrap();
    assert_eq!(
        (u.owner, u.hp, u.plot, sim.state().captured_from(id)),
        (A, 25, plot(8), Some(B))
    );
    assert!(!c6_sim::modifiers::has_ability(
        sim.rules(),
        sim.state(),
        u,
        c6_rules::RuleFlag::CaptureCavalry
    ));
}

#[test]
fn strength_grant_requires_matching_tags_on_the_subject_and_works_on_defense() {
    for (own, mode, bonus) in [
        (UnitKind::Horseman, AttackMode::Melee, 3),
        (UnitKind::Knight, AttackMode::Melee, 3),
        (kind("mongolian_keshig"), AttackMode::Ranged, 3),
        (kind("scythian_horse_archer"), AttackMode::Ranged, 0),
        (kind("sumerian_war_cart"), AttackMode::Melee, 0),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let a = spawn(w, A, own, 5);
            let b = spawn(w, B, UnitKind::Warrior, 6);
            let scores = |w: &WorldMut<'_>| [true, false].map(|atk| strength(w, a, b, atk, mode));
            let before = scores(w);
            w.edit_player_facts(A, |facts| facts.leader = Some(Leader::GenghisKhan));
            assert_eq!(scores(w), before.map(|n| n + bonus), "{own:?}");
        });
    }
}

#[test]
fn keshig_uses_ordu_movement_to_escort_a_builder_through_enemy_control() {
    let r = stock_rules();
    let k = kind("mongolian_keshig");
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::GenghisKhan));
        w.set_war(A, B, true);
        let ordu = r.buildings.iter().find(|b| b.key == "ordu").unwrap().kind;
        w.add_city_building(city, ordu);
        w.edit_player(A, |player| {
            player.strategic_stock[c6_core::ResourceKind::Horses.index()] = 10
        });
        economy::complete_item(w, city, c6_sim::state::ProductionItem::Unit(k));
        let guard = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == k)
            .unwrap()
            .0;
        spawn(w, B, UnitKind::Warrior, 5);
        (guard, spawn(w, A, UnitKind::Builder, 3))
    });
    // InitUnit sets movement before the city's OnUnitInitialized gives
    // the permanent Ordu bonus. The new maximum applies at the next refill.
    assert_eq!(
        sim.state().units().get(guard).unwrap().movement_start,
        MovementPoints::from_whole(4)
    );
    let grants = sim.state().unit_grants(guard);
    assert_eq!(grants.training.xp_bonus(), 25);
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    )
    .unwrap();
    for id in [guard, charge] {
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            c6_sim::movement::max_movement(r, sim.state(), id),
            MovementPoints::from_whole(5)
        );
        let step = view
            .spatial_queries(Default::default())
            .route(id, plot(4))
            .unwrap()[0];
        assert_eq!(step.remaining, MovementPoints::from_whole(3));
    }
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: charge,
            to: plot(4),
        }),
    )
    .unwrap();
    for id in [guard, charge] {
        assert_eq!(sim.state().units().get(id).unwrap().plot, plot(4));
    }
}
