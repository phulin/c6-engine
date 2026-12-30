use super::*;
use c6_core::UnitKind;
use c6_rules::{Leader, MilitaryFormation, training::Training};
use c6_sim::state::{air::Base, game::Waypoint};
use c6_sim::{combat::air::Order, diplomacy};

fn borrow() -> Command {
    Command::Diplomacy(DiplomacyOrder::Levy { city_state: C })
}

fn setup<T>(f: impl FnOnce(&mut WorldMut<'_>, CityId, CityId) -> T) -> (Simulator, T) {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let home = found(w, A, 3);
            found(w, B, 21);
            let provider = found(w, C, 13);
            w.set_met(A, C);
            w.add_envoys(A, C, 3);
            w.set_gold(A, 300_000);
            f(w, home, provider)
        },
    )
}

#[test]
fn levy_price_uses_unit_types_including_support_original_owner_and_multiplicative_discounts() {
    let r = stock_rules();
    let (mut sim, import) = setup(|w, home, _| {
        let ministry = r
            .buildings
            .iter()
            .find(|d| d.key == "gov_citystates")
            .unwrap()
            .kind;
        w.add_city_building(home, ministry);
        w.set_leader(A, Some(Leader::Gilgamesh));
        let veteran = spawn(w, C, UnitKind::Warrior, 12);
        w.set_unit_formation(veteran, MilitaryFormation::Army);
        spawn(w, C, UnitKind::BatteringRam, 11);
        let import = spawn(w, C, UnitKind::Archer, 10);
        w.record_capture(import, B);
        w.set_gold(A, 2600);
        import
    });
    // One quarter of the two unranked prices after two half-price modifiers.
    assert_eq!(
        c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), A, C),
        Some(2600)
    );
    let before = sim.snapshot();
    assert!(sim.execute(A, borrow()).is_err());
    assert_eq!(sim.state(), &before);
    let mut state = before;
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_gold(A, 2601);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, borrow()).unwrap();
    let s = sim.state();
    assert_eq!(s.players().get(A).unwrap().gold, 1);
    assert_eq!(s.players().get(A).unwrap().gold_spent_levying, 26);
    assert_eq!(s.players().get(C).unwrap().gold_spent_levying, 0);
    assert_eq!(s.players().get(C).unwrap().units, vec![import]);
    let army = &s.diplomacy().levies()[0].units;
    assert_eq!(army.len(), 2);
    assert_eq!(
        s.units().get(army[0]).unwrap().formation,
        MilitaryFormation::Army
    );
    assert_eq!(s.units().get(army[1]).unwrap().kind, UnitKind::BatteringRam);
}

#[test]
fn levy_rebuilds_units_without_training_or_orders_and_ticks_on_provider_turn_after_reload() {
    let r = stock_rules();
    let (mut sim, (old, builder)) = setup(|w, _, _| {
        let old = spawn(w, C, UnitKind::Warrior, 12);
        let builder = spawn(w, C, UnitKind::Builder, 12);
        w.link_escort(old, builder);
        {
            w.set_unit_hp(old, 48);
            w.set_unit_level(old, 1);
            w.set_unit_xp(old, w.unit(old).xp_for_next_level());
            w.grant_unit_promotion(
                old,
                r.promotions
                    .iter()
                    .find(|p| p.unit_class == r.unit(UnitKind::Warrior).class)
                    .unwrap()
                    .kind
                    .index(),
            );
            w.set_unit_fortified_turns(old, 2);
            w.set_unit_standing_order(
                old,
                StandingOrder::MoveTo {
                    destination: plot(9),
                    allow_attack: false,
                },
            );
        };
        w.set_waypoints(
            old,
            vec![Waypoint {
                unseen: false,
                plot: plot(9),
                turn: 2,
                tunnel: false,
            }],
        );
        {
            w.add_unit_training(old, Training::Barracks);
            w.set_unit_experience_percent(old, 75);
            w.set_unit_stored_promotions(old, 2);
        };
        (old, builder)
    });
    let saved = sim.state().units().get(old).unwrap().promotions;
    sim.execute(A, borrow()).unwrap();
    let new = sim.state().diplomacy().levies()[0].units[0];
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.own_unit(old).is_none() && view.own_unit(new).is_some());
    assert!(view.iter_legal_promotions(new).next().is_none());
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let check = |s: &GameState, id| {
        let u = s.units().get(id).unwrap();
        assert_eq!((u.level, u.hp, u.promotions), (1, 48, saved));
        assert!(u.can_promote() && u.movement.is_zero() && u.acted_this_turn);
        assert_eq!(u.standing_order, StandingOrder::None);
        assert_eq!(u.fortified_turns, 0);
        assert!(u.escort.is_none());
        assert_eq!(s.unit_grants(id), Default::default());
    };
    check(w.state(), new);
    assert_eq!(w.state().captured_from(new), Some(C));
    assert!(w.state().units().get(builder).unwrap().escort.is_none());
    assert!(w.take_waypoints(old).is_empty() && w.take_waypoints(new).is_empty());
    assert!(w.state().units().get(old).is_none());
    assert_eq!(w.state().unit_grants(old), Default::default());
    let turn = w.state().turn();
    w.set_turn(turn + 28);
    diplomacy::settle_influence(&mut w, C);
    w.set_turn(turn + 29);
    levy::settle(&mut w);
    assert!(w.state().diplomacy().is_levied(new));
    let late = spawn(&mut w, C, UnitKind::Archer, 14);
    let escort = spawn(&mut w, A, UnitKind::Builder, 12);
    w.link_escort(new, escort);
    diplomacy::settle_influence(&mut w, C);
    let s = w.state();
    assert!(s.units().get(new).is_none() && s.diplomacy().levies().is_empty());
    assert!(s.units().get(escort).unwrap().escort.is_none());
    assert_eq!(s.units().get(late).unwrap().owner, C);
    let returned = *s.players().get(C).unwrap().units.last().unwrap();
    assert_eq!(s.captured_from(returned), None);
    check(s, returned);
}

#[test]
fn carrier_kill_removes_cargo_before_later_handoffs_and_recall_removes_new_cargo() {
    let (mut sim, (carrier, plane)) = setup(|w, _, _| {
        w.set_terrain(plot(12), Terrain::Coast, false);
        let carrier = spawn(w, C, UnitKind::AircraftCarrier, 12);
        let plane = spawn(w, C, UnitKind::Fighter, 12);
        w.base_aircraft(plane, Base::Carrier(carrier));
        w.patrol(plane, Some(plot(10)));
        (carrier, plane)
    });
    sim.execute(A, borrow()).unwrap();
    let mut state = sim.snapshot();
    assert!(state.flight(plane).is_none() && state.units().get(plane).is_none());
    assert!(state.units().get(carrier).is_none());
    let borrowed = state.diplomacy().levies()[0].units.clone();
    assert_eq!(borrowed.len(), 1);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let next = spawn(&mut w, A, UnitKind::Fighter, 12);
    w.base_aircraft(next, Base::Carrier(borrowed[0]));
    w.set_war(A, C, true);
    levy::settle(&mut w);
    let s = w.state();
    assert!(s.units().get(next).is_none() && s.units().get(borrowed[0]).is_none());
    assert!(s.flights().is_empty());
    let returned = s.players().get(C).unwrap().units[0];
    assert_eq!(
        s.units().get(returned).unwrap().kind,
        UnitKind::AircraftCarrier
    );
}

#[test]
fn aircraft_processed_before_carrier_can_rebase_after_replacement() {
    let (mut sim, (home, plane)) = setup(|w, home, _| {
        w.set_terrain(plot(12), Terrain::Coast, false);
        let plane = spawn(w, C, UnitKind::Fighter, 12);
        let carrier = spawn(w, C, UnitKind::AircraftCarrier, 12);
        w.base_aircraft(plane, Base::Carrier(carrier));
        w.patrol(plane, Some(plot(10)));
        (home, plane)
    });
    sim.execute(A, borrow()).unwrap();
    let mut state = sim.snapshot();
    let new = state.diplomacy().levies()[0].units[0];
    assert!(state.units().get(plane).is_none() && state.flight(new).is_none());
    assert_eq!(state.units().get(new).unwrap().plot, plot(10));
    {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .reset_unit_movement(new);
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_acted(new, false);
    };
    let mut sim = Simulator::from_snapshot(state);
    let order = Order::Rebase {
        unit: new,
        base: Base::Center(home),
    };
    assert!(c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, order).is_some());
    sim.execute(A, Command::Air(order)).unwrap();
    assert_eq!(sim.state().flight(new).unwrap().base, Base::Center(home));
}

#[test]
fn levy_moves_to_valid_ground_and_provider_defeat_removes_replacements() {
    let (mut sim, old) = setup(|w, _, _| {
        w.set_terrain(plot(4), Terrain::Coast, false);
        let old = spawn(w, C, UnitKind::Warrior, 4);
        w.set_unit_embarked(old, true);
        old
    });
    sim.execute(A, borrow()).unwrap();
    let mut state = sim.snapshot();
    assert!(state.units().get(old).is_none());
    let new = state.diplomacy().levies()[0].units[0];
    let unit = state.units().get(new).unwrap();
    assert!(state.board().is_passable_land(unit.plot));
    assert!(!unit.embarked && unit.movement.is_zero());
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_alive(C, false);
    levy::settle(&mut w);
    assert!(state.units().get(new).is_none());
    assert!(state.players().get(C).unwrap().units.is_empty());
    assert!(state.diplomacy().levies().is_empty());
}

#[test]
fn returned_archer_cannot_inherit_the_providers_interrupted_activation() {
    use c6_ai::NpcDriver;
    let (mut sim, old) = setup(|w, _, _| {
        w.set_active_player(C);
        spawn(w, C, UnitKind::Warrior, 13);
        spawn(w, C, UnitKind::Archer, 9)
    });
    let mut ai = NpcDriver::new();
    let first = npc_order(&sim, &mut ai);
    assert_ne!(first, Command::EndTurn);
    sim.execute(C, first).unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(A);
    let mut major = Simulator::from_snapshot(state);
    major.execute(A, borrow()).unwrap();
    let mut state = major.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(B, C);
    w.add_envoys(B, C, 4);
    levy::settle(&mut w);
    let returned = w
        .state()
        .players()
        .get(C)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| w.state().units().get(*id).unwrap().kind == UnitKind::Archer)
        .unwrap();
    assert_ne!(old, returned);
    w.set_active_player(C);
    w.set_war(A, C, true);
    let target = spawn(&mut w, A, UnitKind::Warrior, 7);
    w.set_unit_hp(target, 1);
    // Isolate ownership from the normal post-levy exhaustion.
    {
        w.set_unit_movement(returned, MovementPoints::from_whole(2));
        w.set_unit_movement_start(returned, w.unit(returned).movement);
        w.set_unit_acted(returned, false);
        w.set_unit_has_moved(returned, false);
        w.set_unit_attacks_remaining(returned, 1);
    };
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    let attack = Command::Combat(CombatOrder::Attack {
        attacker: returned,
        mode: AttackMode::Ranged,
        plot: plot(7),
    });
    sim.validate(C, &attack).unwrap();
    let commands = super::homeland_recruitment::replay(&mut sim, &mut ai, C);
    assert!(!commands.contains(&attack), "{commands:?}");
}

fn give_back() -> Command {
    Command::Diplomacy(DiplomacyOrder::ReturnLevy { city_state: C })
}

#[test]
fn voluntary_return_tracks_an_upgraded_veteran_and_discards_held_orders_and_escorts() {
    let r = stock_rules();
    let (mut sim, ()) = setup(|w, _, _| {
        {
            w.grant_tech(A, c6_core::TechKind::IronWorking);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((c6_core::ResourceKind::Iron.index()) as u16),
                20,
            );
        };
        let old = spawn(w, C, UnitKind::Warrior, 13);
        {
            w.set_unit_hp(old, 72);
            w.set_unit_level(old, 1);
            w.set_unit_xp(old, 24);
            w.grant_unit_promotion(
                old,
                r.promotions
                    .iter()
                    .find(|p| {
                        p.unit_class == r.unit(UnitKind::Warrior).promotion_class
                            && p.parents.is_empty()
                    })
                    .unwrap()
                    .kind
                    .index(),
            );
        };
    });
    sim.execute(A, borrow()).unwrap();
    let unit = sim.state().diplomacy().levies()[0].units[0];
    let mut state = sim.snapshot();
    {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .reset_unit_movement(unit);
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_acted(unit, false);
    };
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
        .unwrap();
    let upgraded = sim.state().diplomacy().levies()[0].units[0];
    let veteran = *sim.state().units().get(upgraded).unwrap();
    assert_eq!(veteran.kind, UnitKind::Swordsman);
    sim.execute(
        A,
        Command::Movement(MovementOrder::FortifyUnit { unit: upgraded }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(upgraded).unwrap().standing_order,
        StandingOrder::HeldFortify
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let escort = spawn(&mut w, A, UnitKind::Builder, 13);
    w.link_escort(upgraded, escort);
    let late = spawn(&mut w, C, UnitKind::Archer, 12);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, give_back()).unwrap();
    let s = sim.state();
    assert!(s.units().get(escort).unwrap().escort.is_none());
    assert!(s.units().get(upgraded).is_none());
    assert_eq!(s.units().get(late).unwrap().owner, C);
    let returned = *s.players().get(C).unwrap().units.last().unwrap();
    let u = s.units().get(returned).unwrap();
    assert_eq!(
        (u.kind, u.hp, u.level, u.xp, u.promotions),
        (UnitKind::Swordsman, 72, 1, 24, veteran.promotions)
    );
    assert_eq!(u.standing_order, StandingOrder::None);
    assert!(u.movement.is_zero() && u.acted_this_turn && u.escort.is_none());
    assert_eq!(s.captured_from(returned), None);
    let first_price = r.unit(UnitKind::Warrior).cost;
    assert_eq!(s.players().get(A).unwrap().gold_spent_levying, first_price);
    assert_eq!(
        c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), A, C),
        Some(i64::from(r.unit(UnitKind::Swordsman).cost + r.unit(UnitKind::Archer).cost) * 100)
    );
    sim.execute(A, borrow()).unwrap();
    assert_eq!(sim.state().diplomacy().levies()[0].units.len(), 2);
    assert_eq!(
        sim.state().players().get(A).unwrap().gold_spent_levying,
        first_price + r.unit(UnitKind::Swordsman).cost + r.unit(UnitKind::Archer).cost
    );
}

#[test]
fn voluntary_return_resets_an_empty_contract_without_transferring_reinforcements() {
    let (mut sim, ()) = setup(|w, _, _| {
        spawn(w, C, UnitKind::Warrior, 12);
    });
    sim.execute(A, borrow()).unwrap();
    let lost = sim.state().diplomacy().levies()[0].units[0];
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.delay_unit_death(lost);
    let fresh = spawn(&mut w, C, UnitKind::Archer, 14);
    let mut sim = Simulator::from_snapshot(state);
    assert!(sim.validate(A, &borrow()).is_err());
    assert!(c6_sim::diplomacy::levy::contract(sim.state(), A, C).is_some());
    sim.execute(A, give_back()).unwrap();
    assert_eq!(sim.state().players().get(C).unwrap().units, vec![fresh]);
    assert!(sim.validate(A, &borrow()).is_ok());
}

#[test]
fn voluntary_return_leaves_inherited_war_until_tie_without_cancel_moment() {
    let (mut sim, ()) = setup(|w, _, _| {
        w.set_met(A, B);
        w.set_met(B, C);
        w.add_envoys(B, C, 2);
        w.set_envoys_available(B, 1);
        spawn(w, C, UnitKind::Warrior, 12);
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    sim.execute(A, borrow()).unwrap();
    sim.execute(A, give_back()).unwrap();
    let returned = sim.state().players().get(C).unwrap().units[0];
    assert!(sim.state().is_at_war(C, B));
    assert_eq!(sim.state().suzerain(C), Some(A));
    sim.execute(A, Command::ForceEndTurn).unwrap();
    sim.execute(B, give_back()).unwrap();
    let before = sim.state().players().get(B).unwrap().ages.era_score;
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: C }),
    )
    .unwrap();
    assert!(!sim.state().is_at_war(C, B));
    assert_eq!(sim.state().suzerain(C), None);
    assert_eq!(sim.state().units().get(returned).unwrap().owner, C);
    assert_eq!(
        sim.state().players().get(B).unwrap().ages.era_score,
        before + 2
    );
}

#[test]
fn return_checks_the_subject_id_and_resets_the_timer_independently_of_unit_flags() {
    let (mut sim, ()) = setup(|w, _, _| {
        spawn(w, C, UnitKind::Warrior, 12);
    });
    let subject = |city_state| Command::Diplomacy(DiplomacyOrder::ReturnLevy { city_state });
    assert!(sim.validate(A, &subject(PlayerId::NONE)).is_err());
    for target in [A, B, C] {
        sim.execute(A, subject(target)).unwrap();
    }
    sim.execute(A, borrow()).unwrap();
    let first = sim.state().diplomacy().levies()[0].units[0];
    sim.execute(A, Command::ForceEndTurn).unwrap();
    assert!(!c6_sim::diplomacy::levy::contract(sim.state(), B, C).is_some());
    sim.execute(B, give_back()).unwrap();
    let mut s: GameState = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(A);
    spawn(&mut w, C, UnitKind::Archer, 14);
    let mut sim = Simulator::from_snapshot(s);
    assert_eq!(
        c6_sim::diplomacy::levy::contract(sim.state(), A, C)
            .map(|l| l.expires.saturating_sub(sim.state().turn())
                + u32::from(sim.state().active_player().index() < C.index())),
        None
    );
    assert!(c6_sim::diplomacy::levy::prepare(sim.rules(), sim.state(), A, C).is_ok());
    assert!(sim.state().diplomacy().is_levied(first));
    assert_eq!(sim.state().units().get(first).unwrap().owner, A);
    sim.execute(A, borrow()).unwrap();
    sim.execute(A, give_back()).unwrap();
    assert!(sim.state().diplomacy().levies().is_empty());
    assert_eq!(sim.state().players().get(C).unwrap().units.len(), 2);
}
