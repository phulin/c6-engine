//! The Intelligence Agency can precede Diplomatic Service under Monarchy.
use super::*;
use crate::state::ProductionItem::{Building, District, RepairBuilding, Unit};
use c6_core::{CivicKind, TechKind, UnitKind};

fn slots(s: &GameState, actor: PlayerId) -> (usize, usize) {
    let p = s.players().get(actor).unwrap();
    (
        p.espionage.occupied_slots(),
        spies::capacity(stock_rules(), s, p),
    )
}

fn train(city: CityId) -> Command {
    Command::City(CityOrder::Produce {
        append: false,
        city,
        item: Unit(UnitKind::Spy),
    })
}

fn agency(w: &mut WorldMut<'_>, city: CityId) -> c6_core::BuildingKind {
    let r = stock_rules();
    let building = |key: &str| r.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let agency = building("gov_spies");
    let p = w.player_mut(ROME).unwrap();
    p.civics.insert(CivicKind::StateWorkforce.index());
    p.set_government(c6_core::GovernmentKind::Monarchy);
    let s = w.state();
    let p = s.players().get(ROME).unwrap();
    assert!(!p.has_civic(CivicKind::DiplomaticService));
    let plaza = economy::district_sites(r, s, s.cities().get(city).unwrap(), p)
        .find(|item| matches!(item, District {kind, ..} if *kind == c6_core::DistrictKind::Government))
        .unwrap();
    for item in [plaza, Building(building("gov_tall")), Building(agency)] {
        economy::can_produce(r, w.state(), city, item).unwrap();
        economy::complete_item(w, city, item);
    }
    assert_eq!(slots(w.state(), ROME), (1, 1));
    assert_eq!(agent(w.state(), ROME, 0).station.unwrap().city, city);
    assert_eq!(
        economy::current_unit_cost(r, w.state(), ROME, UnitKind::Spy),
        300
    );
    assert_eq!(
        economy::gold_purchase_cost_hundredths(r, w.state(), city, Building(agency)),
        None
    );
    visibility::refresh_all(w);
    agency
}

#[test]
fn agency_spy_in_transit_detained_returned_or_killed_before_diplomatic_service() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = capital(w.state(), ROME);
    let target = contact(&mut w, CHINA);
    assert_eq!(slots(w.state(), ROME), (0, 0));
    assert_eq!(
        economy::can_produce(r, w.state(), home, Unit(UnitKind::Spy)),
        Err("no available spy slot")
    );
    agency(&mut w, home);
    let mut sim = loaded(w.state());
    assert!(sim.validate(ROME, &train(home)).is_err());
    sim.execute(ROME, dispatch(0, target)).unwrap();
    assert!(sim.validate(ROME, &train(home)).is_err());
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::FomentUnrest))
        .unwrap();
    assert!(sim.validate(ROME, &train(home)).is_err());
    // 13 less one from the Agency. A five captures, a three kills.
    let turn = end(sim.state(), 0);
    let (caught, _) = resolve(sim.state(), turn, 4);
    assert_eq!(agent(caught.state(), ROME, 0).captured_by, Some(CHINA));
    assert!(caught.validate(ROME, &train(home)).is_err());
    let mut state = caught.snapshot();
    state.world_mut(&mut context).set_active_player(CHINA);
    let mut jailer = loaded(&state);
    let release = Command::Espionage(Order::Release {
        owner: ROME,
        spy: 0,
    });
    jailer.execute(CHINA, release.clone()).unwrap();
    assert!(jailer.validate(CHINA, &release).is_err());
    assert_eq!(agent(jailer.state(), ROME, 0).station.unwrap().city, home);
    assert_eq!(slots(jailer.state(), ROME), (1, 1));
    assert!(economy::can_produce(r, jailer.state(), home, Unit(UnitKind::Spy)).is_err());

    let (mut lost, events) = resolve(sim.state(), turn, 0);
    assert!(events.iter().any(|e| matches!(
        e,
        Notice::SpyMissionResolved {
            outcome: Outcome::Killed,
            ..
        }
    )));
    assert_eq!(slots(lost.state(), ROME), (0, 1));
    assert!(lost.validate(ROME, &dispatch(0, target)).is_err());
    assert_eq!(
        economy::gold_purchase_cost_hundredths(r, lost.state(), home, Unit(UnitKind::Spy)),
        None
    );
    lost.execute(ROME, train(home)).unwrap();
    let mut state = lost.snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_city(home, |c| {
        assert_eq!(c.queue[0].cost, 30000);
        c.queue[0].progress = 29999;
    });
    assert_eq!(
        economy::settle_city_activation(&mut w, home),
        Some(Unit(UnitKind::Spy))
    );
    let replaced = loaded(w.state());
    assert_eq!(slots(replaced.state(), ROME), (1, 1));
    assert_eq!(agent(replaced.state(), ROME, 0).station.unwrap().city, home);
    assert!(replaced.validate(ROME, &train(home)).is_err());
}

fn competing_orders() -> (Simulator, CityId, CityId, c6_core::BuildingKind) {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = capital(w.state(), ROME);
    let other = sovereignty::found(&mut w, ROME);
    let agency = agency(&mut w, other);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Computers.index());
    assert_eq!(slots(w.state(), ROME), (1, 2));
    let mut sim = loaded(w.state());
    sim.execute(
        ROME,
        Command::City(CityOrder::Produce {
            append: false,
            city: other,
            item: Unit(UnitKind::Warrior),
        }),
    )
    .unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::Produce {
            append: true,
            city: other,
            item: Unit(UnitKind::Spy),
        }),
    )
    .unwrap();
    sim.execute(ROME, train(home)).unwrap();
    assert!(sim.validate(ROME, &train(home)).is_ok());
    assert!(sim.validate(ROME, &train(other)).is_err());
    (sim, home, other, agency)
}

#[test]
fn agency_loss_cancels_another_citys_commitment_and_repair_only_restores_capacity() {
    let r = stock_rules();
    let (sim, home, other, agency) = competing_orders();
    let mut context = crate::SimRuntime::setup();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.pillage_building(other, agency);
    assert_eq!(slots(w.state(), ROME), (1, 1));
    w.edit_city(home, |c| c.queue[0].progress = c.queue[0].cost - 1);
    assert_eq!(economy::settle_city_activation(&mut w, home), None);
    assert!(
        w.state()
            .cities()
            .get(home)
            .unwrap()
            .active_order()
            .is_none()
    );
    economy::complete_item(&mut w, other, RepairBuilding(agency));
    assert_eq!(slots(w.state(), ROME), (1, 2));
    economy::can_produce(r, w.state(), home, Unit(UnitKind::Spy)).unwrap();
    lifecycle::ownership::transfer(&mut w, other, CHINA, 100);
    let sim = loaded(w.state());
    assert!(
        !sim.state()
            .cities()
            .get(other)
            .unwrap()
            .has_building(agency)
    );
    assert_eq!(slots(sim.state(), CHINA), (0, 0));
    assert_eq!(slots(sim.state(), ROME), (1, 1));
    assert_eq!(agent(sim.state(), ROME, 0).station.unwrap().city, home);
    assert!(sim.validate(ROME, &train(home)).is_err());
}

#[test]
fn computers_and_four_civics_stack_without_creating_agents_or_granting_minor_slots() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let minor = PlayerId::new(3);
    for owner in [CHINA, minor] {
        w.player_mut(owner)
            .unwrap()
            .techs
            .insert(TechKind::Computers.index());
        assert_eq!(slots(w.state(), owner), (0, usize::from(owner == CHINA)));
        for key in ["diplomatic_service", "nationalism", "ideology", "cold_war"] {
            let civic = r.civics.iter().find(|c| c.key == key).unwrap();
            w.player_mut(owner)
                .unwrap()
                .civics
                .insert(civic.kind.index());
        }
    }
    let sim = loaded(w.state());
    assert_eq!(slots(sim.state(), CHINA), (0, 5));
    assert_eq!(slots(sim.state(), minor), (0, 0));
}

#[test]
fn queued_replacement_is_rechecked_when_promoted_behind_another_citys_commitment() {
    let r = stock_rules();
    let (sim, home, other, _) = competing_orders();
    let mut context = crate::SimRuntime::setup();
    let mut state = loaded(sim.state()).snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_city(other, |c| c.queue[0].progress = c.queue[0].cost - 1);
    assert_eq!(
        economy::settle_city_activation(&mut w, other),
        Some(Unit(UnitKind::Warrior))
    );
    assert!(
        w.state()
            .cities()
            .get(other)
            .unwrap()
            .active_order()
            .is_none()
    );
    assert_eq!(slots(w.state(), ROME), (1, 2));
    economy::can_produce(r, w.state(), home, Unit(UnitKind::Spy)).unwrap();
    assert_eq!(
        economy::can_produce(r, w.state(), other, Unit(UnitKind::Spy)),
        Err("no available spy slot")
    );
}
