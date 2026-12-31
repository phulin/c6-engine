use super::*;
use c6_core::GovernmentKind;
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{Terrain, stock_rules};
use c6_sim::WorldMut;
use c6_sim::state::{Board, GameState, PlayerKind, Unit, UnitOrders};
use c6_sim::{lifecycle, visibility};
fn plot(x: u32) -> PlotId {
    PlotId::new(3 * 24 + x)
}

fn spawn(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, x: u32) -> UnitId {
    let def = stock_rules().unit(kind);
    let mp = MovementPoints::from_whole(def.base_movement as u32);
    w.spawn_unit(Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot: plot(x),
        hp: 100,
        movement: mp,
        movement_start: mp,
        has_moved: false,
        moved_into_zoc: false,
        attacks_remaining: 1,
        charges: def.charges,
        xp: 0,
        level: 0,
        promotions: Default::default(),
        last_trade_partner: c6_core::PlayerId::NONE,
        promotion_choices: None,
        formation: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        orders: UnitOrders::IDLE,
        avoid_capture: false,
        acted_this_turn: false,
        eligible_to_heal: true,
        religion: None,
    })
}

#[test]
fn upgrade_savings_include_units_outside_borders_without_gold() {
    let r = stock_rules();
    let mut s = GameState::new(
        Board::new(24, 8, false, Terrain::Grassland),
        Default::default(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let me = w.add_player(
        "Minor".into(),
        PlayerKind::CityState,
        GovernmentKind::Chiefdom,
    );
    lifecycle::apply_found_city(&mut w, me, UnitId::NONE, plot(6), "Home".into());
    w.set_gold(me, 0);
    w.grant_tech(me, c6_core::TechKind::IronWorking);
    let unit = spawn(&mut w, me, UnitKind::Warrior, 14);
    let sim = c6_sim::Simulator::from_snapshot(s);
    let v = PlayerView::from_simulator(&sim, me).unwrap();
    assert!(v.upgrade_terms(unit).is_none());
    let price = v.upgrade_price(unit).unwrap() as i32;
    let contracts = Contracts::default();
    let preview = Effects::new(&v, &[], &contracts, &v.income_and_production().1);
    let mods = &r
        .policies
        .iter()
        .find(|p| p.key == "professional_army")
        .unwrap()
        .modifiers;
    let savings = whole(value::gold(&v, q8(price) / 2) * 3 / 4);
    assert!(savings > 0);
    assert_eq!(preview.policy(mods, 20), savings);
}

#[test]
fn previews_count_recent_barbarian_pressure_and_known_hostile_types_separately() {
    let r = stock_rules();
    let mut s = GameState::new(
        Board::new(24, 8, false, Terrain::Grassland),
        c6_sim::GameSettings {
            seed: 7,
            map_seed: 7,
            turn_limit: 200,
            content: r.content,
            ..Default::default()
        },
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [me, rival, barb] = [
        PlayerKind::CityState,
        PlayerKind::Major,
        PlayerKind::Barbarian,
    ]
    .map(|kind| w.add_player(format!("{kind:?}"), kind, GovernmentKind::Chiefdom));
    lifecycle::apply_found_city(&mut w, me, UnitId::NONE, plot(6), "Home".into());
    w.set_trade_capacity(me, 2);
    w.set_war(me, rival, true);
    spawn(&mut w, me, UnitKind::Warrior, 7);
    let enemy = spawn(&mut w, rival, UnitKind::Scout, 8);
    spawn(&mut w, barb, UnitKind::Swordsman, 5);
    visibility::refresh_all(&mut w);
    let sim = c6_sim::Simulator::from_snapshot(s.clone());
    let view = PlayerView::from_simulator(&sim, me).unwrap();
    let mut memory = Vec::new();
    crate::npc::homeland::age_reports(&view, &mut memory);
    crate::npc::homeland::observe(&view, &mut memory);
    assert!(memory.iter().any(|s| s.unit == enemy));
    let contracts = Contracts::default();
    let military = Effects::new(&view, &memory, &contracts, &view.income_and_production().1);
    // Each selected modifier contributes once. The civic preview has no
    // extra per-government copy of the active government rows.
    for (gov, amount) in [
        (GovernmentKind::Communism, 10),
        (GovernmentKind::CorporateLibertarianism, -10),
    ] {
        let expected = military.city_yields(
            Yields {
                science: amount,
                ..Yields::ZERO
            },
            Some(view.city_yields(view.player().capital)),
            50,
        );
        assert_ne!(expected, 0);
        assert_eq!(military.government(r.government(gov), 50), expected);
    }
    let strength = |predicate| ModifierDef {
        target: c6_rules::TargetKind::Combat,
        channel: Channel::CombatStrength,
        op: ModifierOp::Add(5),
        predicate,
    };
    let discipline = strength(Predicate::CombatVsBarbarian);
    assert!(military.policy(std::slice::from_ref(&discipline), 50) > 0);
    assert_eq!(
        military.policy(&[strength(Predicate::Always)], 50),
        10 * ONE
    );
    assert_eq!(
        military.policy(
            &[strength(Predicate::All(vec![
                Predicate::CombatInOrUnitAdjacentToOwned
            ]))],
            50
        ),
        0
    );
    assert_eq!(
        military.policy(
            &[strength(Predicate::All(vec![Predicate::CombatAttacking]))],
            50
        ),
        10 * ONE
    );
    let rate = view.trade_capacity() as i32 * ONE;
    let y = Yields::whole(0, 0, 2, 0, 0, 0);
    assert_ne!(rate, 0);
    for predicate in [
        Predicate::Always,
        Predicate::FriendlyTerritory,
        Predicate::InternationalRoute,
    ] {
        let m = ModifierDef {
            target: c6_rules::TargetKind::City,
            channel: Channel::TradeSent,
            predicate,
            op: ModifierOp::AddYields(y),
        };
        assert_eq!(military.policy(&[m], 50), whole(military.stream(rate, 50)));
    }
    for s in &mut memory {
        s.age = 11;
    }
    let later = Effects::new(&view, &memory, &contracts, &view.income_and_production().1);
    assert_eq!(later.policy(&[discipline], 50), 0);
    assert_eq!(later.policy(&[strength(Predicate::Always)], 50), 10 * ONE);
}

#[test]
fn strategic_air_preview_checks_current_era_then_the_best_available_unit() {
    use c6_rules::Era::{Atomic, Information};
    let r = stock_rules();
    let policy = &r
        .policies
        .iter()
        .find(|p| p.key == "strategic_air_force")
        .unwrap()
        .modifiers;
    let tech = |key: &str| r.techs.iter().find(|t| t.key == key).unwrap().kind;
    let mut state = GameState::new(
        Board::new(24, 8, false, Terrain::Plains),
        c6_sim::GameSettings {
            seed: 7,
            map_seed: 7,
            turn_limit: 200,
            content: r.content,
            ..Default::default()
        },
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let me = w.add_player(
        "Minor".into(),
        PlayerKind::CityState,
        GovernmentKind::Chiefdom,
    );
    let city = lifecycle::apply_found_city(&mut w, me, UnitId::NONE, plot(6), "Port".into());
    let worked = w.state().board().geometry().neighbors_raw(plot(6));
    w.set_city_population(city, 6);
    w.set_city_worked_plots(city, worked.into());
    let contracts = Contracts::default();
    for (era, unlock, positive) in [
        (Atomic, "advanced_flight", false),
        (Atomic, "combined_arms", true),
        (Information, "advanced_flight", false),
        (Information, "lasers", true),
    ] {
        w.set_era(me, era);
        w.grant_tech(me, tech(unlock));
        w.set_highest_melee_strength(me, 1);
        let sim = c6_sim::Simulator::from_snapshot(w.state().clone());
        let view = PlayerView::from_simulator(&sim, me).unwrap();
        let effects = Effects::new(&view, &[], &contracts, &view.income_and_production().1);
        assert_eq!(effects.policy(policy, 50) > 0, positive, "{era:?} {unlock}");
    }
}
