use super::*;
use c6_core::DistrictKind;
use c6_sim::CityOrder;
use c6_sim::progression;
use c6_state::ProductionItem::{self, District, RepairBuilding, RepairDistrict};

fn site(kind: DistrictKind, x: u32) -> ProductionItem {
    District {
        kind,
        plot: plot(x),
    }
}
fn cost(s: &GameState, item: ProductionItem) -> i32 {
    economy::production_cost_hundredths(stock_rules().0, s, A, item)
}
fn kind(key: &str) -> DistrictKind {
    stock_rules()
        .0
        .districts
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn build(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind, x: u32) {
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(stock_rules().0, w, &rt, city, site(kind, x));
}

fn research(w: &mut WorldMut<'_>, tech: c6_core::TechKind) {
    w.player_mut(A).unwrap().set_current_tech(Some(tech));
    assert_eq!(
        progression::credit_science(stock_rules().0, w, A, 1_000_000),
        Some(tech)
    );
}

#[test]
fn prices_use_the_larger_whole_percent_and_leave_spaceports_fixed() {
    let (rules, ids) = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let mut p = w.player_mut(A).unwrap();
        for i in 0..30 {
            p.insert_civic(c6_core::CivicKind::new(i as u16));
        }
        for i in 0..12 {
            p.insert_tech(c6_core::TechKind::new(i as u16));
        }
    });
    // 30/61 civics floors to 49%. Aqueducts scale but never get the specialty discount.
    assert_eq!(cost(sim.state(), site(kind("aqueduct"), 3)), 19400);
    assert_eq!(cost(sim.state(), site(ids.spaceport, 3)), 180000);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for i in 0..rules.techs.len() {
        w.player_mut(A)
            .unwrap()
            .insert_tech(c6_core::TechKind::new(i as u16));
    }
    assert_eq!(cost(w.state(), site(ids.campus, 3)), 54000);
    assert_eq!(cost(w.state(), site(kind("dam"), 3)), 81000);
    assert_eq!(cost(w.state(), site(ids.spaceport, 3)), 180000);
}

#[test]
fn a_pillaged_campus_counts_but_other_types_reprice_only_on_refresh() {
    let ids = stock_rules().1;
    let (sim, third) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 7);
        let third = found(w, A, 12);
        found(w, B, 20);
        w.player_mut(A).unwrap().insert_tech(ids.writing);
        research(w, ids.astrology);
        build(w, one, ids.campus, 3);
        build(w, two, ids.campus, 8);
        let id = w.state().board().district(plot(8)).unwrap();
        w.edit_district(id, |d| d.pillaged = true);
        third
    });
    let holy = site(ids.holy_site, 13);
    assert_eq!(cost(sim.state(), holy), 6300);
    let mut s: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert_eq!(cost(&s, holy), 6300);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    research(&mut w, ids.mining);
    // 2 completed / 2 unlocked. The 40% discount floors 54 to 32 before scaling.
    assert_eq!(cost(w.state(), holy), 4000);
    assert_eq!(cost(w.state(), site(ids.campus, 13)), 6800);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city: third,
            item: holy,
        }),
    )
    .unwrap();
    assert_eq!(cost(sim.state(), holy), 4000);
    // The first site consumes the discount before the building is finished.
    assert_eq!(cost(sim.state(), site(ids.holy_site, 6)), 6800);
}

#[test]
fn government_plaza_uses_twenty_five_percent_and_ignores_unfinished_campuses() {
    let (rules, ids) = stock_rules();
    let plaza = site(kind("government"), 13);
    let (mut sim, two) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 7);
        found(w, A, 12);
        found(w, B, 20);
        w.player_mut(A).unwrap().insert_tech(ids.writing);
        w.player_mut(A).unwrap().insert_civic(ids.c_state_workforce);
        build(w, one, ids.campus, 3);
        two
    });
    let campus = site(ids.campus, 8);
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city: two,
            item: campus,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    research(&mut w, ids.mining);
    assert_eq!(cost(w.state(), plaza), 3500);
    assert_eq!(
        economy::credit_production(rules, &mut w, sim.runtime(), two, 10000),
        Some(campus)
    );
    w.player_mut(A)
        .unwrap()
        .set_current_civic(Some(ids.c_code_of_laws));
    assert_eq!(
        progression::credit_culture(rules, &mut w, A, 100000),
        Some(ids.c_code_of_laws)
    );
    assert_eq!(cost(w.state(), plaza), 2700);
}

#[test]
fn locked_cost_and_work_survive_replacement_cancellation_research_and_resume() {
    let (rules, ids) = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        research(w, ids.writing);
        city
    });
    let item = site(ids.campus, 3);
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assert_eq!(cost(w.state(), item), 5800);
    assert_eq!(
        economy::credit_production(rules, &mut w, sim.runtime(), city, 1267),
        None
    );
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Unit(ids.scout),
        }),
    )
    .unwrap();
    sim.execute(A, Command::City(CityOrder::QueueProduction { city, item }))
        .unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[1].progress,
        1267
    );
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 1 }),
    )
    .unwrap();
    let mut s: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    research(&mut s.world_mut(&mut log), ids.mining);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let active = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!((active.progress, active.cost), (1267, 5800));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    assert_eq!(
        economy::credit_production(rules, &mut w, sim.runtime(), city, 4533),
        Some(item)
    );
    let id = w.state().board().district(plot(3)).unwrap();
    w.edit_district(id, |d| d.pillaged = true);
    assert_eq!(cost(w.state(), RepairDistrict(id)), 1500);
    assert_eq!(
        cost(w.state(), RepairBuilding(ids.library)),
        (rules.building(ids.library).cost + 3) / 4 * 100
    );
}

#[test]
fn a_unique_replacement_is_one_unlocked_type_and_counts_its_own_copies() {
    let ids = stock_rules().1;
    let seowon = kind("seowon");
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 7);
        found(w, A, 12);
        found(w, B, 19);
        {
            let mut p = w.player_mut(A).unwrap();
            p.set_leader(Some(c6_rules::Leader::Seondeok));
            p.unique_districts_mut().insert(seowon.index());
            p.insert_tech(ids.writing);
            p.insert_tech(ids.astrology);
        }
        build(w, one, seowon, 3);
        build(w, two, seowon, 8);
        research(w, ids.mining);
    });
    assert_eq!(cost(sim.state(), site(ids.holy_site, 13)), 4000);
    assert_eq!(cost(sim.state(), site(seowon, 13)), 3400);
}

#[test]
fn thanh_receives_but_does_not_raise_the_specialty_discount() {
    let ids = stock_rules().1;
    let thanh = kind("thanh");
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        let mut p = w.player_mut(A).unwrap();
        p.set_leader(Some(c6_rules::Leader::LadyTrieu));
        p.unique_districts_mut().insert(thanh.index());
        p.insert_tech(ids.writing);
        w.set_feature(plot(4), c6_rules::Feature::Woods);
        build(w, city, ids.campus, 4);
        research(w, ids.bronze_working);
        // One Campus and one unlocked specialty. At 2% progress the
        // discounted base of 16 costs 18, versus 31 at full price.
        assert_eq!(cost(w.state(), site(thanh, 5)), 1800);
        w.claim_plot_for_city(city, plot(5));
        build(w, city, thanh, 5);
        assert_eq!(cost(w.state(), site(thanh, 6)), 3100);
        // A second specialty unlock drops the average to 1/2, not 2/2.
        research(w, ids.astrology);
        assert_eq!(cost(w.state(), site(ids.holy_site, 6)), 6800);
    });
}

#[test]
fn resuming_a_site_requotes_its_type_for_other_cities_only() {
    let ids = stock_rules().1;
    let (mut sim, (city, others)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let others = [7, 12, 17].map(|x| found(w, A, x));
        found(w, B, 21);
        w.player_mut(A).unwrap().insert_tech(ids.writing);
        research(w, ids.astrology);
        (city, others)
    });
    let holy = site(ids.holy_site, 3);
    for item in [holy, ProductionItem::Unit(ids.scout)] {
        sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
            .unwrap();
    }
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for (id, x) in others.into_iter().zip([8, 13, 18]) {
        build(&mut w, id, ids.campus, x);
    }
    // Three Campuses raise the average to 1.5 but only reprice Campuses.
    let other = site(ids.holy_site, 6);
    assert_eq!(cost(&s, other), 6300);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction { city, item: holy }),
    )
    .unwrap();
    assert_eq!(cost(sim.state(), holy), 6300);
    assert_eq!(cost(sim.state(), other), 3700);
}
