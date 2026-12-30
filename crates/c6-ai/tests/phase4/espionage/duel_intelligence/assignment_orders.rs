//! Spy command eligibility at player changes and after checkpoint restore.
use super::*;
use c6_core::{BuildingKind, DistrictKind, UnitKind};

fn check(sim: &Simulator, actor: PlayerId, order: Order, legal: bool) {
    let detached = PlayerView::new(sim.world(), actor).unwrap();
    assert_eq!(
        sim.validate(actor, &Command::Espionage(order)).is_ok(),
        legal,
        "{order:?}"
    );
    for v in [view(sim, actor), detached] {
        assert_eq!(v.can_order_spy(order), legal);
        let offered = match order {
            Order::Escape { spy, route } => v.spy_escape_routes(spy).any(|r| r == route),
            _ => continue,
        };
        assert_eq!(offered, legal, "{order:?}");
    }
}

fn run(sim: &mut Simulator, actor: PlayerId, order: Order) {
    check(sim, actor, order, true);
    let mut replay = restore(sim.state());
    let cmd = Command::Espionage(order);
    assert_eq!(
        sim.execute(actor, cmd.clone()).unwrap(),
        replay.execute(actor, cmd).unwrap()
    );
    assert_eq!(sim.state(), replay.state());
}

const CANCEL: Order = Order::Recall { spy: 0 };
fn job(mission: Mission) -> Order {
    Order::Operate { spy: 0, mission }
}

#[test]
fn promotion_and_cancel_preserve_the_local_post_and_spend_only_one_spys_moves() {
    let rules = stock_rules();
    let promotion = rules
        .promotions
        .iter()
        .find(|p| p.spy == Some(SpyEffect::EstablishReduction(100)))
        .unwrap()
        .kind;
    let promote = Order::Promote { spy: 0, promotion };
    for (actor, host) in [(A, B), (B, A)] {
        let mut state = setup();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(actor);
        let home = capital(w.state(), actor);
        let city = capital(w.state(), host);
        super::unit_activation::reserve_training_slot(&mut w, actor);
        economy::complete_item(&mut w, home, ProductionItem::Unit(UnitKind::Spy));
        w.edit_spies(actor, |v| {
            v[0].as_mut().unwrap().choices.insert(promotion.index());
        });
        let mut sim = restore(&state);
        let travel = Order::Dispatch { spy: 0, city };
        let center = job(Mission::Counterspy);
        let guard = Order::Operate {
            spy: 1,
            mission: Mission::GuardDistrict(
                sim.state()
                    .board()
                    .district(sim.state().cities().get(home).unwrap().plot)
                    .unwrap(),
            ),
        };
        check(&sim, host, center, false);
        check(&sim, actor, travel, true);
        run(&mut sim, actor, promote);
        check(&sim, actor, travel, false);
        run(&mut sim, actor, center);
        check(&sim, actor, guard, false);
        run(&mut sim, actor, CANCEL);
        check(&sim, actor, travel, false);
        run(&mut sim, actor, guard);
        let mut sim = restore(sim.state());
        until(&mut sim, 2, actor);
        run(&mut sim, actor, travel);
        let journey = agent(&sim, actor).station.unwrap().assignment.unwrap();
        assert_eq!((journey.mission, journey.completes), (Mission::Travel, 6));
        check(&sim, actor, CANCEL, false);
        until(&mut sim, 6, actor);
        run(&mut sim, actor, job(Mission::ListeningPost));
        assert_eq!(
            view(&sim, actor)
                .has_met(host)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    sim.rules(),
                    sim.state(),
                    actor,
                    host
                )
                .level()),
            Some(1)
        );
        run(&mut sim, actor, CANCEL);
        assert_eq!(agent(&sim, actor).station.unwrap().city, city);
        assert_eq!(
            view(&sim, actor)
                .has_met(host)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    sim.rules(),
                    sim.state(),
                    actor,
                    host
                )
                .level()),
            Some(0)
        );
        check(&sim, actor, CANCEL, false);
        run(&mut sim, actor, job(Mission::GainSources));
        until(&mut sim, 14, actor);
        assert!(view(&sim, actor).player().espionage.missions().is_empty());
        check(&sim, actor, job(Mission::GainSources), false);
        run(&mut sim, actor, CANCEL);
        let return_post = agent(&sim, actor).station.unwrap();
        assert_eq!(return_post.city, home);
        assert_eq!(return_post.assignment.unwrap().completes, 18);
        check(&sim, actor, center, false);
        until(&mut sim, 18, actor);
        run(&mut sim, actor, center);
    }
}

#[test]
fn cancelled_siphon_drops_its_peak_and_an_abort_restores_travel_before_the_next_order() {
    let rules = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = capital(w.state(), B);
    district(&mut w, DistrictKind::CommercialHub);
    let site = district(&mut w, DistrictKind::IndustrialZone);
    w.add_city_building(city, BuildingKind::Workshop);
    w.edit_city(city, |c| {
        c.building_plots.push((BuildingKind::Workshop, site))
    });
    let policy = rules
        .policies
        .iter()
        .find(|p| p.key == "machiavellianism")
        .unwrap()
        .kind;
    w.player_mut(A).unwrap().active_policies_mut().push(policy);
    let mut sim = restore(&state);
    dispatch(&mut sim, A, B);
    until(&mut sim, 7, A);
    run(&mut sim, A, job(Mission::SiphonFunds));
    until(&mut sim, 8, A);
    let peak = agent(&sim, A).station.unwrap().assignment.unwrap();
    assert!(peak.siphon > 0);
    assert_eq!(peak.completes, 13);
    run(&mut sim, A, CANCEL);
    check(&sim, A, CANCEL, true);
    run(&mut sim, A, job(Mission::SabotageProduction));
    assert_eq!(
        agent(&sim, A).station.unwrap().assignment.unwrap().siphon,
        0
    );
    until(&mut sim, 8, B);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut context)
        .pillage_building(city, BuildingKind::Workshop);
    let mut sim = restore(&state);
    check(&sim, A, CANCEL, false);
    until(&mut sim, 9, A);
    assert!(view(&sim, A).player().espionage.missions().is_empty());
    assert_eq!(sim.state().cities().get(city).unwrap().siphoned_gold, 0);
    run(&mut sim, A, CANCEL);
    assert_eq!(
        agent(&sim, A).station.unwrap().assignment.unwrap().mission,
        Mission::Travel
    );
}

#[test]
fn copied_civics_cannot_open_a_city_state_spy_slot() {
    let rules = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for civic in rules.civics.iter().filter(|c| c.grants_spy) {
        w.player_mut(C).unwrap().civics.insert(civic.kind.index());
    }
    let sim = restore(&state);
    assert_eq!(
        c6_sim::espionage::capacity(sim.rules(), sim.state(), view(&sim, C).player()),
        0
    );
    assert!(
        economy::can_produce(
            rules,
            sim.state(),
            capital(&state, C),
            ProductionItem::Unit(UnitKind::Spy)
        )
        .is_err()
    );
}

#[test]
fn unavailable_orders_do_not_disclose_hidden_cities_or_foreign_agents() {
    for (actor, host) in [(A, B), (B, A)] {
        let mut state = setup();
        let city = capital(&state, host);
        let plot = state.cities().get(city).unwrap().plot;
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(actor);
        w.update_player_sight(actor, |p, _, _| {
            p.discovered.remove(plot.index());
        });
        let sim = restore(&state);
        let error = |order| {
            check(&sim, actor, order, false);
            sim.validate(actor, &Command::Espionage(order)).unwrap_err()
        };
        let release = |spy| Order::Release { owner: host, spy };
        assert_eq!(error(release(0)), error(release(u16::MAX)));
        let travel = |city| Order::Dispatch { spy: 0, city };
        assert_eq!(error(travel(city)), error(travel(CityId::NONE)));
    }
}

#[test]
fn escape_is_the_only_order_until_the_route_is_chosen_and_no_promotions_apply_in_transit() {
    let mut sim = restore(&setup());
    dispatch(&mut sim, A, B);
    until(&mut sim, 8, A);
    run(&mut sim, A, job(Mission::FomentUnrest));
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(108..135);
    let (sim, _) = advance(state, 16);
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = (0..10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&seed| {
            let mut rng = seed;
            rng.below(1);
            rng.below(216) >= 206
        })
        .unwrap();
    let mut sim = restore(&state);
    let escape = Order::Escape {
        spy: 0,
        route: DistrictKind::CityCenter,
    };
    check(&sim, A, CANCEL, false);
    check(&sim, A, job(Mission::ListeningPost), false);
    let promo = agent(&sim, A).choices.iter_ones().next().unwrap();
    let promote = Order::Promote {
        spy: 0,
        promotion: c6_core::PromotionKind::new(promo as u16),
    };
    check(&sim, A, promote, false);
    check(&sim, B, escape, false);
    run(&mut sim, A, escape);
    check(&sim, A, escape, false);
    check(&sim, A, promote, false);
    let (mut sim, _) = advance(sim.snapshot(), 20);
    run(&mut sim, A, promote);
    check(
        &sim,
        A,
        Order::Dispatch {
            spy: 0,
            city: capital(sim.state(), B),
        },
        false,
    );
    run(&mut sim, A, job(Mission::Counterspy));
}

#[test]
fn ongoing_listening_post_can_be_cancelled_before_automation_for_promotion_or_travel() {
    let mut sim = restore(&setup());
    dispatch(&mut sim, A, B);
    until(&mut sim, 8, A);
    run(&mut sim, A, job(Mission::ListeningPost));
    assert!(agent(&sim, A).moves_spent);
    until(&mut sim, 9, A);
    assert!(!agent(&sim, A).moves_spent);
    let mut continuing = restore(sim.state());
    until(&mut continuing, 9, B);
    assert!(agent(&continuing, A).moves_spent);
    assert_eq!(
        view(&continuing, A)
            .has_met(B)
            .then(|| c6_sim::diplomacy::intelligence::sources(
                continuing.rules(),
                continuing.state(),
                A,
                B
            )
            .level()),
        Some(1)
    );
    // A pending choice is a separate control. An active assignment still
    // blocks promotion, even after movement is restored.
    let promotion = stock_rules()
        .promotions
        .iter()
        .find(|p| p.spy == Some(SpyEffect::EstablishReduction(100)))
        .unwrap()
        .kind;
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_spies(A, |agents| {
            agents[0]
                .as_mut()
                .unwrap()
                .choices
                .insert(promotion.index());
        });
    let mut ready = restore(&state);
    let promote = Order::Promote { spy: 0, promotion };
    check(&ready, A, promote, false);
    run(&mut ready, A, CANCEL);
    run(&mut ready, A, promote);
    check(&ready, A, CANCEL, false);
    run(&mut sim, A, CANCEL);
    assert_eq!(
        view(&sim, A)
            .has_met(B)
            .then(
                || c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), A, B).level()
            ),
        Some(0)
    );
    run(&mut sim, A, CANCEL);
    assert_eq!(
        agent(&sim, A).station.unwrap().assignment.unwrap().mission,
        Mission::Travel
    );
    assert!(view(&sim, A).player().espionage.missions().is_empty());
}
