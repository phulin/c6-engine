mod consulate;
mod hunza;
use super::*;
use crate::{
    lifecycle,
    progression::{grant_civic, grant_technology},
};
use c6_rules::Era::{Industrial, Modern};
use c6_state::WorldMut;

fn add(w: &mut WorldMut<'_>, kind: PlayerKind) -> PlayerId {
    let (r, i) = stock_rules();
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        kind,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ))
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId) {
    let (r, i) = stock_rules();
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(Difficulty::Deity));
    let plot = PlotId::new(34);
    let u = crate::world::spawn_unit(r, w, owner, i.settler, plot, None);
    let city = lifecycle::apply_found_city(r, i, w, owner, u, plot, String::new());
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(i.ancient_walls)
    );
}

fn field() -> GameState {
    GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        stock_rules().0.wonders.len(),
    )
}

#[test]
fn walls_can_finish_shared_engineering_or_precede_a_later_assignment() {
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Industrial);
    let majors: [_; 6] = std::array::from_fn(|_| add(&mut w, PlayerKind::Major));
    let early = add(&mut w, PlayerKind::CityState);
    for &major in &majors[..3] {
        grant_technology(r, &mut w, major, i.engineering);
    }
    assert_eq!(
        w.state().players().get(early).unwrap().tech_progress[i.engineering.index()],
        15900
    );
    found(&mut w, early);
    let p = w.state().players().get(early).unwrap();
    assert!(p.has_tech(i.engineering));
    assert_eq!(p.tech_progress[i.engineering.index()], 0);
    let late = add(&mut w, PlayerKind::CityState);
    assert_eq!(
        w.state().players().get(late).unwrap().tech_progress[i.engineering.index()],
        0
    );
    // A later qualifying major overwrites the Eureka without clearing it.
    assert!(crate::progression::boost_tech(
        r,
        &mut w,
        late,
        i.engineering
    ));
    grant_technology(r, &mut w, majors[3], i.engineering);
    let p = w.state().players().get(late).unwrap();
    assert!(p.tech_boosts.contains(i.engineering.index()));
    assert_eq!(p.tech_progress[i.engineering.index()], 15900);
    assert!(!p.has_tech(i.engineering));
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
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let majors: [_; 6] = std::array::from_fn(|_| add(&mut w, PlayerKind::Major));
    w.set_world_era(Industrial);
    // Supply prior discoveries. A new player doesn't inherit these balances.
    for &major in &majors {
        grant_technology(r, &mut w, major, i.engineering);
        grant_civic(r, &mut w, major, i.c_political_philosophy);
    }
    w.set_turn(182);
    let minor = add(&mut w, PlayerKind::CityState);
    found(&mut w, minor);
    let p = w.state().players().get(minor).unwrap();
    assert_eq!(p.tech_progress[i.engineering.index()], 6300);
    assert_eq!(p.civic_progress[i.c_political_philosophy.index()], 0);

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
                grant_technology(r, &mut w, major, k);
                let expected = if n < 2 {
                    0
                } else {
                    num(&data["techs"][20]["progress_q8"][index.to_string()])
                };
                let p = w.state().players().get(minor).unwrap();
                assert!(!p.has_tech(k));
                assert_eq!(
                    p.tech_progress_precise(k.index()),
                    i64::from(expected) * c6_state::income::TICK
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
                grant_civic(r, &mut w, major, k);
                let expected = if n < 2 {
                    0
                } else {
                    num(&data["civics"][20]["progress_q8"][index.to_string()])
                };
                let p = w.state().players().get(minor).unwrap();
                assert!(!p.has_civic(k));
                assert_eq!(
                    p.civic_progress_precise(k.index()),
                    i64::from(expected) * c6_state::income::TICK
                );
            }
        }
    }
}

#[test]
fn trader_price_follows_both_research_tracks_before_another_credit() {
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = add(&mut w, PlayerKind::Major);
    let city = lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(34),
        String::new(),
    );
    w.player_mut(actor).unwrap().set_trade_capacity(1);
    crate::progression::grant_civic(r, &mut w, actor, i.c_foreign_trade);
    let item = ProductionItem::Unit(i.trader);
    order(&mut w, city, item);
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].cost, 4100);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(economy::settle_city_activation(r, &mut w, &rt, city), None);
    let paid = w.state().cities().get(city).unwrap().queue[0].progress;
    assert!(paid > 0);
    for tech in [i.mining, i.pottery] {
        crate::progression::grant_technology(r, &mut w, actor, tech);
    }
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].cost, 4200);
    crate::progression::grant_civic(r, &mut w, actor, i.c_code_of_laws);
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
        economy::faith_purchase_cost_hundredths(r, w.state(), city, i.trader),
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
    let (r, _) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    w.edit_archaeology(|a| {
        a.land_generated = true;
        a.sea_generated = true;
    });
    for seat in 0..3 {
        let mut p = w.player_mut(PlayerId::new(seat)).unwrap();
        for n in clans[4].as_array().unwrap() {
            p.insert_tech(
                r.techs
                    .iter()
                    .find(|t| n == t.collection_index)
                    .unwrap()
                    .kind,
            );
        }
        for n in survey["civics"].as_array().unwrap() {
            p.insert_civic(
                r.civics
                    .iter()
                    .find(|c| n == c.collection_index)
                    .unwrap()
                    .kind,
            );
        }
    }
    let mut rt = SimRuntime::rebuild(&s);
    log.clear();
    crate::world::barbarians::activate_research(r, &mut s.world_mut(&mut log), barb);
    rt.sync_spatial(r, &s, &mut log);
    rt.verify_matches_rebuild(&s).unwrap();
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
