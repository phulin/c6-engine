use super::*;
use c6_core::GovernmentKind;
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{Terrain, stock_rules};
use c6_sim::WorldMut;
use c6_sim::state::{Board, GameState, Player, PlayerKind, StandingOrder, Unit};
use c6_sim::{SimRuntime, lifecycle, visibility};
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
        promotion_choices: None,
        formation: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        standing_order: StandingOrder::None,
        avoid_capture: false,
        acted_this_turn: false,
        eligible_to_heal: true,
        religion: None,
    })
}

#[test]
fn previews_count_recent_barbarian_pressure_and_known_hostile_types_separately() {
    let r = stock_rules();
    let mut s = GameState::new(
        7,
        7,
        200,
        Board::new(24, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [me, rival, barb] = [
        PlayerKind::CityState,
        PlayerKind::Major,
        PlayerKind::Barbarian,
    ]
    .map(|kind| {
        w.add_player(Player::new(
            PlayerId::NONE,
            format!("{kind:?}"),
            kind,
            192,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ))
    });
    lifecycle::apply_found_city(&mut w, me, UnitId::NONE, plot(6), "Home".into());
    w.player_mut(me).unwrap().set_trade_capacity(2);
    w.set_war(me, rival, true);
    spawn(&mut w, me, UnitKind::Warrior, 7);
    let enemy = spawn(&mut w, rival, UnitKind::Scout, 8);
    spawn(&mut w, barb, UnitKind::Swordsman, 5);
    let rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(&mut w);
    let view = PlayerView::new(c6_sim::World::from_parts(r, &s, &rt), me).unwrap();
    let mut memory = Vec::new();
    crate::npc::homeland::observe(&view, &mut memory, true);
    assert!(memory.iter().any(|s| s.unit == enemy));
    let contracts = Contracts::default();
    let military = Effects::new(
        &view,
        &memory,
        &contracts,
        &view.research_and_production().1,
    );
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
            &[strength(Predicate::All(vec![Predicate::CombatNearOwned(
                1
            )]))],
            50
        ),
        0
    );
    assert_eq!(
        military.policy(
            &[strength(Predicate::All(vec![Predicate::CombatNearOwned(
                0
            )]))],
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
    let later = Effects::new(
        &view,
        &memory,
        &contracts,
        &view.research_and_production().1,
    );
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
        7,
        7,
        200,
        Board::new(24, 8, false, Terrain::Plains),
        r.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let me = w.add_player(Player::new(
        PlayerId::NONE,
        "Minor".into(),
        PlayerKind::CityState,
        192,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let city = lifecycle::apply_found_city(&mut w, me, UnitId::NONE, plot(6), "Port".into());
    let worked = w.state().board().geometry().neighbors_raw(plot(6));
    w.edit_city(city, |c| {
        c.population = 6;
        c.worked_plots = worked.into()
    });
    let contracts = Contracts::default();
    for (era, unlock, positive) in [
        (Atomic, "advanced_flight", false),
        (Atomic, "combined_arms", true),
        (Information, "advanced_flight", false),
        (Information, "lasers", true),
    ] {
        let mut p = w.player_mut(me).unwrap();
        p.set_era(era);
        p.insert_tech(tech(unlock));
        p.set_highest_melee_strength(1);
        let rt = SimRuntime::rebuild(w.state());
        let view = PlayerView::new(c6_sim::World::from_parts(r, w.state(), &rt), me).unwrap();
        let effects = Effects::new(&view, &[], &contracts, &view.research_and_production().1);
        assert_eq!(effects.policy(policy, 50) > 0, positive, "{era:?} {unlock}");
    }
}
