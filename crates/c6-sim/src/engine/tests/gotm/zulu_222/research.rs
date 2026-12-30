use c6_core::{CivicKind, TechKind, UnitKind};
mod consulate;
mod hunza;
use super::*;
use crate::WorldMut;
use crate::{
    lifecycle,
    progression::{grant_civic, grant_technology},
};
use c6_rules::Era::{Industrial, Modern};

fn add(w: &mut WorldMut<'_>, kind: PlayerKind) -> PlayerId {
    let r = stock_rules();
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        kind,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ))
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId) {
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(Difficulty::Deity));
    let plot = PlotId::new(34);
    let u = crate::world::spawn_unit(w, owner, UnitKind::Settler, plot, None);
    let city = lifecycle::apply_found_city(w, owner, u, plot, String::new());
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(c6_core::BuildingKind::AncientWalls)
    );
}

fn field() -> GameState {
    GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        stock_rules().wonders.len(),
    )
}

#[test]
fn walls_can_finish_shared_engineering_or_precede_a_later_assignment() {
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Industrial);
    let majors: [_; 6] = std::array::from_fn(|_| add(&mut w, PlayerKind::Major));
    let early = add(&mut w, PlayerKind::CityState);
    for &major in &majors[..3] {
        grant_technology(&mut w, major, TechKind::Engineering);
    }
    assert_eq!(
        w.state().players().get(early).unwrap().tech_progress[TechKind::Engineering.index()],
        15900
    );
    found(&mut w, early);
    let p = w.state().players().get(early).unwrap();
    assert!(p.has_tech(TechKind::Engineering));
    assert_eq!(p.tech_progress[TechKind::Engineering.index()], 0);
    let late = add(&mut w, PlayerKind::CityState);
    assert_eq!(
        w.state().players().get(late).unwrap().tech_progress[TechKind::Engineering.index()],
        0
    );
    // A later qualifying major overwrites the Eureka without clearing it.
    assert!(crate::progression::boost_tech(
        &mut w,
        late,
        TechKind::Engineering
    ));
    grant_technology(&mut w, majors[3], TechKind::Engineering);
    let p = w.state().players().get(late).unwrap();
    assert!(p.tech_boosts.contains(TechKind::Engineering.index()));
    assert_eq!(p.tech_progress[TechKind::Engineering.index()], 15900);
    assert!(!p.has_tech(TechKind::Engineering));
}

#[test]
#[ignore = "requires the opening and submission GOTM 222 ratings"]
fn gotm_222_late_city_state_research() {
    let data: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222_RATINGS").unwrap()).unwrap(),
    )
    .unwrap();
    let boosted = |table: &Value| {
        table["boosted"]
            .as_array()
            .unwrap()
            .contains(&Value::from(18))
    };
    for n in 6..12 {
        assert!(!boosted(&data["opening"]["techs"][n]));
    }
    for n in (6..12).chain(14..21) {
        assert!(boosted(&data["techs"][n]));
    }
    for (n, points) in [(17, 159), (19, 63), (20, 63)] {
        assert_eq!(data["techs"][n]["progress_q8"]["18"], points * 256);
    }
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let majors: [_; 6] = std::array::from_fn(|_| add(&mut w, PlayerKind::Major));
    w.set_world_era(Industrial);
    // Supply prior discoveries. A new player doesn't inherit these balances.
    for &major in &majors {
        grant_technology(&mut w, major, TechKind::Engineering);
        grant_civic(&mut w, major, CivicKind::PoliticalPhilosophy);
    }
    w.set_turn(182);
    let minor = add(&mut w, PlayerKind::CityState);
    found(&mut w, minor);
    let p = w.state().players().get(minor).unwrap();
    assert_eq!(p.tech_progress[TechKind::Engineering.index()], 6300);
    assert_eq!(p.civic_progress[CivicKind::PoliticalPhilosophy.index()], 0);

    // Supply threshold events, not inferred dates or individual research orders.
    for (era, techs, civics) in [
        (
            Industrial,
            &[26, 31, 35, 36, 41][..],
            &[10, 31, 32, 33, 37, 39][..],
        ),
        (Modern, &[42][..], &[38][..]),
    ] {
        w.set_world_era(era);
        for &index in techs {
            let k = r
                .techs
                .iter()
                .find(|d| d.collection_index == index)
                .unwrap()
                .kind;
            for (n, &major) in majors[..3].iter().enumerate() {
                grant_technology(&mut w, major, k);
                let expected = if n < 2 {
                    0
                } else {
                    num(&data["techs"][20]["progress_q8"][index.to_string()])
                };
                let p = w.state().players().get(minor).unwrap();
                assert!(!p.has_tech(k));
                assert_eq!(
                    p.tech_progress_precise(k.index()),
                    i64::from(expected) * crate::state::income::TICK
                );
            }
        }
        for &index in civics {
            let k = r
                .civics
                .iter()
                .find(|d| d.collection_index == index)
                .unwrap()
                .kind;
            for (n, &major) in majors[..3].iter().enumerate() {
                grant_civic(&mut w, major, k);
                let expected = if n < 2 {
                    0
                } else {
                    num(&data["civics"][20]["progress_q8"][index.to_string()])
                };
                let p = w.state().players().get(minor).unwrap();
                assert!(!p.has_civic(k));
                assert_eq!(
                    p.civic_progress_precise(k.index()),
                    i64::from(expected) * crate::state::income::TICK
                );
            }
        }
    }
}

#[test]
fn trader_price_follows_both_research_tracks_before_another_credit() {
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = add(&mut w, PlayerKind::Major);
    let city =
        lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, PlotId::new(34), String::new());
    w.player_mut(actor).unwrap().trade_capacity = 1;
    crate::progression::grant_civic(&mut w, actor, CivicKind::ForeignTrade);
    let item = ProductionItem::Unit(UnitKind::Trader);
    order(&mut w, city, item);
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].cost, 4100);
    assert_eq!(economy::settle_city_activation(&mut w, city), None);
    let paid = w.state().cities().get(city).unwrap().queue[0].progress;
    assert!(paid > 0);
    for tech in [TechKind::Mining, TechKind::Pottery] {
        crate::progression::grant_technology(&mut w, actor, tech);
    }
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].cost, 4200);
    crate::progression::grant_civic(&mut w, actor, CivicKind::CodeOfLaws);
    let q = w.state().cities().get(city).unwrap().queue[0];
    assert_eq!((q.cost, q.progress), (4300, paid));
    assert_eq!(
        economy::gold_purchase_cost_hundredths(r, w.state(), city, item),
        Some(17000)
    );
    w.edit_age(actor, |a| {
        a.age = Age::Golden;
        a.dedications.insert(Dedication::Monumentality as usize);
    });
    assert_eq!(
        economy::faith_purchase_cost_hundredths(r, w.state(), city, UnitKind::Trader),
        Ok(8500)
    );
}

#[test]
#[ignore = "requires the GOTM 222 pair and clan survey"]
fn gotm_222_shared_research_refreshes_barbarian_surveys() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let clans = read("C6_GOTM_222_CLANS");
    let survey = &clans[5];
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let barb = add(&mut w, PlayerKind::Barbarian);
    // Hold the observed footprint fixed in fog. Supply existing deposits
    // and the sharing threshold without assigning actual discovery turns.
    w.update_player_sight(barb, |p, _, _| {
        for n in survey["explored"].as_array().unwrap() {
            p.discovered.insert(num(n) as usize);
        }
    });
    let reports = survey["resources"].as_object().unwrap();
    let mut deposits = vec![];
    for (n, tile) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        let Some(name) = tile["r"].as_str() else {
            continue;
        };
        let name = name.strip_prefix("RESOURCE_").unwrap().to_ascii_lowercase();
        let Some(plots) = reports.get(&name) else {
            continue;
        };
        let kind = r.resources.iter().find(|k| k.key == name).unwrap().kind;
        w.set_resource(PlotId::new(n as u32), kind);
        let expected = plots.as_array().unwrap().iter().any(|v| v == n);
        deposits.push((n, kind, expected));
    }
    assert_eq!(deposits.len(), 138);
    assert_eq!(deposits.iter().filter(|x| x.2).count(), 81);
    {
        let a = w.archaeology_mut();
        a.land_generated = true;
        a.sea_generated = true;
    };
    for seat in 0..3 {
        let p = w.player_mut(PlayerId::new(seat)).unwrap();
        for n in clans[4].as_array().unwrap() {
            p.techs.insert(
                r.techs
                    .iter()
                    .find(|t| n == t.collection_index)
                    .unwrap()
                    .kind
                    .index(),
            );
        }
        for n in survey["civics"].as_array().unwrap() {
            p.civics.insert(
                r.civics
                    .iter()
                    .find(|c| n == c.collection_index)
                    .unwrap()
                    .kind
                    .index(),
            );
        }
    }
    context.changes = Default::default();
    crate::world::barbarians::activate_research(&mut s.world_with_rules(r, &mut context), barb);

    context.verify_matches_rebuild(&s).unwrap();
    let p = s.players().get(barb).unwrap();
    assert_eq!((p.techs.count(), p.civics.count()), (43, 31));
    for (n, kind, expected) in deposits {
        assert_eq!(
            p.remembered[n].resource,
            if expected {
                kind
            } else {
                c6_core::ResourceKind::NONE
            },
            "plot {n}"
        );
    }
    for plot in [2599, 2781, 796, 1351] {
        assert!(
            !survey["visible"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == plot)
        );
        assert!(p.remembered[plot].resource.is_some());
    }
}
