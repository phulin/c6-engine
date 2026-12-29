use super::{
    super::wetlands::{found, read},
    *,
};
use crate::lifecycle::ownership::transfer;
use c6_core::{CityId, Yields};
use c6_rules::{CityState, great_people::actions::Legacy};

fn minor(w: &mut WorldMut<'_>, kind: CityState) -> PlayerId {
    let id = add(w, PlayerKind::CityState);
    w.player_mut(id).unwrap().set_city_state(Some(kind));
    w.set_met(PlayerId::new(0), id);
    id
}

fn district(w: &mut WorldMut<'_>, city: CityId, key: &str, q: u32) {
    let (r, _) = stock_rules();
    let kind = r.districts.iter().find(|d| d.key == key).unwrap().kind;
    let plot = PlotId::new(q);
    w.transfer_territory(city, plot);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
}

fn amenities(w: &mut WorldMut<'_>, city: CityId, target: i16) {
    let net = economy::city_net_amenities(stock_rules().0, w.state(), city);
    w.edit_city(city, |c| c.luxury_amenities += target - net as i16);
}

fn building(key: &str) -> c6_core::BuildingKind {
    stock_rules()
        .0
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}

#[test]
fn consulate_faith_survives_as_a_signed_change_after_envoys_leave() {
    let (r, _) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = add(&mut w, PlayerKind::Major);
    let b = add(&mut w, PlayerKind::Major);
    let faith = minor(&mut w, CityState::Jerusalem);
    let trade = minor(&mut w, CityState::Muscat);
    found(&mut w, 0, 11);
    found(&mut w, 1, 18);
    let city = found(&mut w, 1, 65);
    for id in [faith, trade] {
        w.add_envoys(a, id, 6);
    }
    transfer(r, &mut w, city, a, 100);
    district(&mut w, city, "diplomatic_quarter", 66);
    amenities(&mut w, city, 1);
    let k = building("consulate");
    let quote = |s: &GameState| economy::building_output(r, s, city, k).unwrap();
    assert_eq!(quote(w.state()), Yields::whole(0, 0, 4, 0, 0, 0));
    assert_eq!(
        economy::building_output(r, w.state(), city, building("chancery"))
            .unwrap()
            .faith,
        300
    );
    let revenue = |s: &GameState| economy::city_yields(r, s, city).faith;
    let base = revenue(w.state());
    economy::create_building(r, &mut w, city, k);
    assert_eq!(revenue(w.state()), base);
    w.remove_envoys(a, faith, 4);
    assert_eq!(quote(w.state()).faith, -200);
    assert_eq!(revenue(w.state()), base - 200);
    w.pillage_building(city, k);
    assert_eq!(revenue(w.state()), base);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, ProductionItem::RepairBuilding(k));
    assert_eq!(revenue(w.state()), base - 200);
    let mut restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = restored.world_mut(&mut log);
    assert_eq!(quote(w.state()).faith, -200);
    w.add_envoys(a, faith, 1);
    assert_eq!(quote(w.state()).faith, 0);
    w.remove_envoys(a, faith, 1);
    transfer(r, &mut w, city, b, 100);
    transfer(r, &mut w, city, a, 100);
    amenities(&mut w, city, 1);
    w.add_envoys(a, faith, 1);
    assert_eq!(quote(w.state()).faith, 200);
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with Consulate grants"]
fn gotm_222_consulate_grants_on_transfer() {
    use CityState::*;
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let rows = &ratings["production"]["science"];
    let (r, _) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    let minors = [
        Samarkand,
        MohenjoDaro,
        Kabul,
        Jerusalem,
        Chinguetti,
        Caguana,
        Venice,
        Vilnius,
        Muscat,
        Cardiff,
        Yerevan,
        HongKong,
        Hunza,
    ];
    let ids = minors.map(|k| minor(&mut w, k));
    let cities: Vec<_> = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let q = num(&c["plot"]);
            let owner = num(&rows[q.to_string()]["original"]);
            (found(&mut w, owner, q), q, owner)
        })
        .collect();
    // Supply the number of active medium grants at each copy boundary.
    // Identities within a category and actual envoy orders aren't observed.
    for &(city, q, owner) in &cities {
        match q {
            2317 => w.add_envoys(a, ids[3], 3),
            2267 => {
                for n in [4, 10] {
                    w.add_envoys(a, ids[n], 3);
                }
            }
            _ => {}
        }
        if owner != 0 {
            transfer(r, &mut w, city, a, 100);
        }
    }
    for n in [0, 1, 5, 6, 7, 8, 12] {
        w.add_envoys(a, ids[n], 3);
    }
    let consulate = building("consulate");
    let mut counts = [0; 4];
    for &(city, q, _) in &cities {
        amenities(&mut w, city, 1);
        let row = &rows[q.to_string()]["consulate"];
        assert_eq!(row["envoys"], serde_json::json!([16, 6, 0]));
        assert_eq!(row["temple"], 6);
        let expected = num(&row["faith"]);
        counts[expected as usize / 2] += 1;
        let quote = |kind| economy::building_output(r, w.state(), city, kind).unwrap();
        assert_eq!(
            quote(consulate),
            Yields::whole(0, 0, 16, 0, 6, expected as i32),
            "{q}"
        );
        let temple = building("temple");
        assert_eq!(quote(temple).faith - r.building(temple).yields.faith, 600);
    }
    assert_eq!(counts, [8, 0, 3, 17]);
    let city = cities.iter().find(|c| c.1 == 2322).unwrap().0;
    let record = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 2322)
        .unwrap();
    let history = report(&pair, record);
    assert_eq!(history["BuildingsConstructed"]["210"], 6);
    assert_eq!(history["BuildingsConstructed"]["211"], 7);
    district(&mut w, city, "diplomatic_quarter", 2323);
    amenities(&mut w, city, 1);
    let before = economy::city_yields(r, w.state(), city);
    economy::create_building(r, &mut w, city, consulate);
    let change = economy::city_yields(r, w.state(), city) - before;
    assert_eq!(change, Yields::whole(0, 0, 16, 0, 6, 6));
    for (key, n) in [("Faith", change.faith), ("Culture", change.culture)] {
        assert_eq!(
            num(&history[key]["211"]) - num(&history[key]["210"]),
            n as u32 / 100
        );
    }
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with domestic itinerary"]
fn gotm_222_unpowered_lab_with_eighteen_locks() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let p = &ratings["production"];
    let saved = &p["science"]["1510"];
    let record = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 1510)
        .unwrap();
    let history = report(&pair, record);
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let city = found(&mut w, 0, 1510);
    let origin = found(&mut w, 0, 2026);
    let route = &p["incoming"];
    let path: Vec<_> = route["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| PlotId::new(num(v)))
        .collect();
    assert_eq!(route["turn"], 204);
    assert_eq!(route["plot"], 1510);
    assert_eq!(path[0], PlotId::new(2026));
    assert_eq!(path[7], PlotId::new(1510));
    let trader = crate::world::spawn_unit(r, &mut w, a, i.trader, path[7], None);
    w.add_trade_route(c6_state::TradeRoute {
        owner: a,
        origin,
        destination: city,
        trader_unit: trader,
        path,
        started_turn: 204,
        turns_remaining: 0,
    });
    for (key, q) in [
        ("campus", 1659),
        ("entertainment_complex", 1657),
        ("ikanda", 1434),
    ] {
        district(&mut w, city, key, q);
    }
    for key in [
        "library",
        "university",
        "stable",
        "armory",
        "military_academy",
        "arena",
        "zoo",
    ] {
        economy::create_building(r, &mut w, city, building(key));
    }
    w.retire_person(a, Legacy::Universities);
    w.retire_person(a, Legacy::Laboratories);
    assert_eq!(saved["worked"], saved["locked"]);
    let jobs: Vec<_> = saved["locked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| {
            let plot = PlotId::new(num(q));
            w.transfer_territory(city, plot);
            plot
        })
        .collect();
    assert_eq!(jobs.len(), 18);
    w.edit_city(city, |c| {
        c.population = 18;
        c.locked_plots = jobs.clone();
        c.worked_plots = jobs;
    });
    for key in [
        "five_year_plan",
        "rationalism",
        "military_research",
        "third_alternative",
    ] {
        let card = r.policies.iter().find(|p| p.key == key).unwrap();
        w.player_mut(a)
            .unwrap()
            .active_policies_mut()
            .push(card.kind);
        economy::building_policies::attach(r, &mut w, a, card.kind);
    }
    assert_eq!(
        economy::trade::city_trade_route_yields(r, w.state(), city).science,
        0
    );
    let science = |s: &GameState| {
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city)
            .income
            .science
    };
    for (turn, count, base) in [("210", 15, 32 * 256), ("211", 16, 42 * 256 + 128)] {
        assert_eq!(history["BuildingsConstructed"][turn], count);
        assert_eq!(history["Population"][turn], 18);
        if count == 16 {
            economy::create_building(r, &mut w, city, i.research_lab);
            economy::power::settle(r, &mut w, a);
            assert_eq!(
                p["power"]["1510"]["loads"],
                serde_json::json!([["research_lab", 768]])
            );
            assert_eq!(p["power"]["1510"]["received"], serde_json::json!([]));
            assert_eq!(w.state().cities().get(city).unwrap().required_power(r), 3);
        }
        amenities(&mut w, city, 1);
        assert_eq!(science(w.state()), base);
        amenities(&mut w, city, 3);
        assert_eq!(
            science(w.state()) >> 8,
            i64::from(num(&history["Science"][turn]))
        );
    }
}

#[test]
fn last_envoy_loss_preserves_the_consulate_debit() {
    let (r, _) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = add(&mut w, PlayerKind::Major);
    add(&mut w, PlayerKind::Major);
    let faith = minor(&mut w, CityState::Yerevan);
    found(&mut w, 0, 11);
    found(&mut w, 1, 18);
    let city = found(&mut w, 1, 65);
    w.add_envoys(a, faith, 3);
    transfer(r, &mut w, city, a, 100);
    w.remove_envoys(a, faith, 3);
    district(&mut w, city, "diplomatic_quarter", 66);
    amenities(&mut w, city, 1);
    let base = economy::city_yields(r, w.state(), city);
    economy::create_building(r, &mut w, city, building("consulate"));
    assert_eq!(
        economy::city_yields(r, w.state(), city).faith,
        base.faith - 200
    );
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with Consulate grants"]
fn gotm_222_consulate_and_oasis_after_growth() {
    use CityState::*;
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let saved = &ratings["production"]["science"]["2322"];
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let neighbor = found(&mut w, 0, 2026);
    let city = found(&mut w, 4, 2322);
    transfer(r, &mut w, city, a, 100);
    for kind in [
        Samarkand,
        MohenjoDaro,
        Jerusalem,
        Chinguetti,
        Caguana,
        Venice,
        Vilnius,
        Muscat,
        Yerevan,
        Hunza,
    ] {
        let id = minor(&mut w, kind);
        w.add_envoys(a, id, 3);
    }
    for (id, key, q) in [
        (neighbor, "government", 2174),
        (neighbor, "ikanda", 2175),
        (city, "campus", 2249),
        (city, "commercial_hub", 2248),
        (city, "diplomatic_quarter", 2323),
    ] {
        assert!(pair["cities"].as_array().unwrap().iter().any(|row| {
            row["districts"].as_array().unwrap().iter().any(|d| {
                d["plot"] == q
                    && d["complete"] == true
                    && d["type"] == format!("DISTRICT_{}", key.to_uppercase())
            })
        }));
        district(&mut w, id, key, q);
    }
    w.retire_person(a, Legacy::Universities);
    for k in [i.library, i.university] {
        economy::create_building(r, &mut w, city, k);
    }
    let card = r
        .policies
        .iter()
        .find(|d| d.key == "five_year_plan")
        .unwrap();
    w.player_mut(a)
        .unwrap()
        .active_policies_mut()
        .push(card.kind);
    let mut locks = Vec::new();
    for job in saved["locked"].as_array().unwrap() {
        let q = PlotId::new(num(job));
        w.transfer_territory(city, q);
        locks.push(q);
    }
    let oasis = PlotId::new(2321);
    w.transfer_territory(city, oasis);
    assert_eq!(locks.len(), 7);
    assert_eq!(saved["worked"].as_array().unwrap().len(), 8);
    assert!(
        saved["worked"]
            .as_array()
            .unwrap()
            .iter()
            .any(|q| q == 2321)
    );
    w.edit_city(city, |c| {
        c.population = 7;
        c.locked_plots = locks.clone();
        c.worked_plots = locks;
    });
    amenities(&mut w, city, 1);
    let row = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 2322)
        .unwrap();
    let graph = report(&pair, row);
    let before = economy::city_output_whole(r, w.state(), city);
    assert_eq!(graph["Population"]["210"], 7);
    assert_eq!(graph["Population"]["211"], 8);
    economy::create_building(r, &mut w, city, building("consulate"));
    // The Oasis is the sole unlocked job in the submission. Supply that
    // assignment rather than reconstruct the priorities of the missing turn.
    w.edit_city(city, |c| {
        c.population = 8;
        c.worked_plots.push(oasis);
    });
    amenities(&mut w, city, 1);
    let after = economy::city_output_whole(r, w.state(), city);
    for (idx, key) in [
        (0, "Food"),
        (2, "Gold"),
        (3, "Science"),
        (4, "Culture"),
        (5, "Faith"),
    ] {
        assert_eq!(
            after[idx] - before[idx],
            (num(&graph[key]["211"]) - num(&graph[key]["210"])) as i32,
            "{key}"
        );
    }
    for (t, y) in [("210", before), ("211", after)] {
        assert_eq!(y[3], num(&graph["Science"][t]) as i32);
    }
}

#[test]
#[ignore = "requires the GOTM 222 pair and Consulate ratings"]
fn gotm_222_consulate_war_and_peace_at_transfer() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let rows = &ratings["production"]["science"];
    let (r, _) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let host = found(&mut w, 4, 2322);
    let late = found(&mut w, 1, 2267);
    transfer(r, &mut w, host, a, 100);
    district(&mut w, host, "diplomatic_quarter", 2323);
    let k = building("consulate");
    economy::create_building(r, &mut w, host, k);
    let [_, _, opponent] = [
        CityState::Jerusalem,
        CityState::Chinguetti,
        CityState::Yerevan,
    ]
    .map(|kind| {
        let id = minor(&mut w, kind);
        w.add_envoys(a, id, 3);
        id
    });
    amenities(&mut w, host, 1);
    let output = |s: &GameState, city| economy::building_output(r, s, city, k).unwrap().faith;
    assert_eq!(
        output(w.state(), host),
        100 * num(&rows["2322"]["consulate"]["faith"]) as i32
    );
    // Controlled branch. Supply a declaration by the minor, which keeps
    // the defender's tokens. Only the two peaceful grants can be erased.
    w.set_war(opponent, a, true);
    assert_eq!(output(w.state(), host), 400);
    transfer(r, &mut w, late, a, 100);
    amenities(&mut w, late, 1);
    assert_eq!(output(w.state(), late), 0);
    w.set_war(opponent, a, false);
    assert_eq!(output(w.state(), late), 200);
    assert_eq!(output(w.state(), host), 600);
    // A new transfer with all three active restores the submitted balance.
    transfer(r, &mut w, late, PlayerId::new(1), 100);
    transfer(r, &mut w, late, a, 100);
    amenities(&mut w, late, 1);
    assert_eq!(
        output(w.state(), late),
        100 * num(&rows["2267"]["consulate"]["faith"]) as i32
    );
}
