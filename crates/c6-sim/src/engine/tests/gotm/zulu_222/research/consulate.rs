use c6_core::{BuildingKind, UnitKind};
mod amenities;
use super::{
    super::wetlands::{found, read},
    *,
};
use crate::lifecycle::ownership::transfer;
use c6_core::{CityId, Yields};
use c6_rules::{CityState, great_people::actions::Legacy};

fn minor(w: &mut WorldMut<'_>, kind: CityState) -> PlayerId {
    let id = add(w, PlayerKind::CityState);
    w.player_mut(id).unwrap().city_state = Some(kind);
    w.set_met(PlayerId::new(0), id);
    id
}

fn district(w: &mut WorldMut<'_>, city: CityId, key: &str, q: u32) {
    let r = stock_rules();
    let kind = r.districts.iter().find(|d| d.key == key).unwrap().kind;
    let plot = PlotId::new(q);
    w.transfer_territory(city, plot);
    economy::complete_item(w, city, ProductionItem::District { kind, plot });
}

fn amenities(w: &mut WorldMut<'_>, city: CityId, target: i16) {
    let net = economy::city_net_amenities(stock_rules(), w.state(), city);
    w.edit_city(city, |c| c.luxury_amenities += target - net as i16);
}

fn building(key: &str) -> c6_core::BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}

#[test]
fn consulate_faith_survives_as_a_signed_change_after_envoys_leave() {
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    transfer(&mut w, city, a, 100);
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
    economy::create_building(&mut w, city, k);
    assert_eq!(revenue(w.state()), base);
    w.remove_envoys(a, faith, 4);
    assert_eq!(quote(w.state()).faith, -200);
    assert_eq!(revenue(w.state()), base - 200);
    w.pillage_building(city, k);
    assert_eq!(revenue(w.state()), base);
    economy::complete_item(&mut w, city, ProductionItem::RepairBuilding(k));
    assert_eq!(revenue(w.state()), base - 200);
    let mut restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = restored.world_mut(&mut context);
    assert_eq!(quote(w.state()).faith, -200);
    w.add_envoys(a, faith, 1);
    assert_eq!(quote(w.state()).faith, 0);
    w.remove_envoys(a, faith, 1);
    transfer(&mut w, city, b, 100);
    transfer(&mut w, city, a, 100);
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
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
            transfer(&mut w, city, a, 100);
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
    economy::create_building(&mut w, city, consulate);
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
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    let trader = crate::world::spawn_unit(&mut w, a, UnitKind::Trader, path[7], None);
    w.add_trade_route(crate::state::TradeRoute {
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
        economy::create_building(&mut w, city, building(key));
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
        economy::building_policies::attach(&mut w, a, card.kind);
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
            economy::create_building(&mut w, city, BuildingKind::ResearchLab);
            economy::power::settle(&mut w, a);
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

    // The returned governor is assigned but not yet established. This
    // restores the personal eight points while the Chamber still costs two.
    economy::create_building(&mut w, origin, building("gov_tall"));
    economy::create_building(&mut w, city, BuildingKind::Monument);
    w.player_mut(a).unwrap().set_governor_titles(1);
    crate::diplomacy::loyalty::apply_assign_governor(&mut w, a, Pingala, city);
    w.advance_governors(a);
    assert!(!w.state().players().get(a).unwrap().is_established(Pingala));
    amenities(&mut w, city, 3);
    // The Science fixture omits improvements. Use the recorded Food
    // to decide starvation, which would otherwise cost four loyalty.
    let mut output =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
    output.food_q8 = i64::from(num(&history["Food"]["211"])) * 256;
    assert!(crate::diplomacy::loyalty::settle(&mut w, city, output).is_none());
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.identity.last_change_q8, num(&saved["last_q8"]) as i32);
    assert_eq!(c.loyalty_q8(), num(&saved["loyalty_q8"]) as i32);
    assert!(!c.identity.trend.losing());
}

#[test]
fn last_envoy_loss_preserves_the_consulate_debit() {
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = add(&mut w, PlayerKind::Major);
    add(&mut w, PlayerKind::Major);
    let faith = minor(&mut w, CityState::Yerevan);
    found(&mut w, 0, 11);
    found(&mut w, 1, 18);
    let city = found(&mut w, 1, 65);
    w.add_envoys(a, faith, 3);
    transfer(&mut w, city, a, 100);
    w.remove_envoys(a, faith, 3);
    district(&mut w, city, "diplomatic_quarter", 66);
    amenities(&mut w, city, 1);
    let base = economy::city_yields(r, w.state(), city);
    economy::create_building(&mut w, city, building("consulate"));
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
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let neighbor = found(&mut w, 0, 2026);
    let city = found(&mut w, 4, 2322);
    transfer(&mut w, city, a, 100);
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
    for k in [BuildingKind::Library, BuildingKind::University] {
        economy::create_building(&mut w, city, k);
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
    for key in [
        "apprenticeship",
        "industrialization",
        "steel",
        "scientific_theory",
    ] {
        let tech = r.techs.iter().find(|d| d.key == key).unwrap();
        assert!(
            ratings["techs"][0]["known"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == tech.collection_index)
        );
        w.player_mut(a).unwrap().techs.insert(tech.kind.index());
    }
    let feudalism = r.civics.iter().find(|d| d.key == "feudalism").unwrap();
    w.player_mut(a)
        .unwrap()
        .civics
        .insert(feudalism.kind.index());
    for &plot in &locks {
        let tile = &pair["end"]["plots"][plot.index()];
        let key = tile["im"]
            .as_str()
            .unwrap()
            .trim_start_matches("IMPROVEMENT_")
            .to_lowercase();
        let kind = r.improvements.iter().find(|d| d.key == key).unwrap().kind;
        w.set_improvement(plot, kind);
        if let Some(name) = tile["r"].as_str() {
            let key = name.trim_start_matches("RESOURCE_").to_lowercase();
            w.set_resource(
                plot,
                r.resources.iter().find(|d| d.key == key).unwrap().kind,
            );
        }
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
    let queue = &saved["queue"];
    assert_eq!(queue["orders"], serde_json::json!([[1, queue["lab"]]]));
    assert_eq!(queue["lab_progress"], 9798);
    assert_eq!(queue["consulate_progress"], 0);
    assert_eq!(queue["bonuses"], serde_json::json!([2, 2, 2]));
    let industrial = minor(&mut w, Cardiff);
    w.add_envoys(a, industrial, 3);
    let production = |s: &GameState| economy::city_output_whole(r, s, city)[1];
    assert_eq!(
        production(w.state()),
        num(&graph["Production"]["208"]) as i32
    );
    heartbeat(&mut w, a);
    let before = economy::city_output_whole(r, w.state(), city);
    assert_eq!(before[1], num(&graph["Production"]["209"]) as i32);
    assert_eq!(before[1], num(&graph["Production"]["210"]) as i32);
    assert_eq!(graph["Population"]["210"], 7);
    assert_eq!(graph["Population"]["211"], 8);
    economy::create_building(&mut w, city, building("consulate"));
    // The Oasis is the sole unlocked job in the submission. Supply that
    // assignment rather than reconstruct the priorities of the missing turn.
    w.edit_city(city, |c| {
        c.population = 8;
        c.worked_plots.push(oasis);
    });
    amenities(&mut w, city, 1);
    // The account records accumulated progress, not its start turn.
    assert_eq!(production(w.state()), before[1]);
    let lab = ProductionItem::Building(BuildingKind::ResearchLab);
    let amount = num(&queue["lab_progress"]) as i32 * 25;
    w.edit_city(city, |c| {
        c.queue.push(crate::state::ProductionOrder {
            item: lab,
            cost: r.building(BuildingKind::ResearchLab).cost * 100,
            progress: amount / 64,
            fraction: (amount % 64) as u8,
        })
    });
    let after = economy::city_output_whole(r, w.state(), city);
    assert_eq!(after[1], num(&graph["Production"]["211"]) as i32);
    for (idx, key) in [
        (0, "Food"),
        (1, "Production"),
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
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let host = found(&mut w, 4, 2322);
    let late = found(&mut w, 1, 2267);
    transfer(&mut w, host, a, 100);
    district(&mut w, host, "diplomatic_quarter", 2323);
    let k = building("consulate");
    economy::create_building(&mut w, host, k);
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
    transfer(&mut w, late, a, 100);
    amenities(&mut w, late, 1);
    assert_eq!(output(w.state(), late), 0);
    w.set_war(opponent, a, false);
    assert_eq!(output(w.state(), late), 200);
    assert_eq!(output(w.state(), host), 600);
    // A new transfer with all three active restores the submitted balance.
    transfer(&mut w, late, PlayerId::new(1), 100);
    transfer(&mut w, late, a, 100);
    amenities(&mut w, late, 1);
    assert_eq!(
        output(w.state(), late),
        100 * num(&rows["2267"]["consulate"]["faith"]) as i32
    );
}

fn heartbeat(w: &mut WorldMut<'_>, actor: PlayerId) {
    w.edit_age(actor, |a| {
        a.age = Age::Heroic;
        a.dedications.insert(Dedication::HeartbeatOfSteam as usize);
    });
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with City v51 and BuildQueue v16"]
fn gotm_222_production_categories_and_heartbeat() {
    use ProductionItem::*;
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    heartbeat(&mut w, a);
    w.edit_age(a, |age| {
        age.dedications.insert(Dedication::ToArms as usize);
    });
    // The history includes Public Works and excludes Ilkum. Supply one
    // completed enactment without assigning a date to its withdrawal.
    let works = r
        .policies
        .iter()
        .find(|p| p.key == "public_works")
        .unwrap()
        .kind;
    let past = ratings["policies"]["enacted"].as_array().unwrap();
    assert!(past.iter().any(|k| k == "public_works") && !past.iter().any(|k| k == "ilkum"));
    w.player_mut(a).unwrap().active_policies_mut().push(works);
    crate::progression::government::retract_policy_modifiers(&mut w, a, works);
    w.player_mut(a).unwrap().active_policies_mut().clear();
    // The production changes fix counts at each threshold, but cannot
    // distinguish which industrial state supplies the medium grant.
    for (kind, n) in [
        (CityState::Kabul, 6),
        (CityState::Cardiff, 3),
        (CityState::HongKong, 1),
    ] {
        let id = minor(&mut w, kind);
        w.add_envoys(a, id, n);
    }
    let mut counts = [0; 3];
    for row in pair["cities"].as_array().unwrap() {
        let q = num(&row["plot"]);
        let id = found(&mut w, 0, q);
        let data = &ratings["production"]["science"][q.to_string()]["queue"];
        let orders = data["orders"].as_array().unwrap();
        let idx = orders.first().map_or(2, |o| num(&o[0]) as usize);
        counts[idx] += 1;
        // Only the operating buildings participate in the flat schedule.
        for key in data["intact"].as_array().unwrap() {
            let k = building(key.as_str().unwrap());
            w.edit_city(id, |c| {
                c.buildings.insert(k.index());
            });
        }
        let schedule = economy::envoys::Schedule::new(r, w.state(), a);
        let c = w.state().cities().get(id).unwrap();
        for (index, item) in [
            Unit(UnitKind::Warrior),
            Building(BuildingKind::ResearchLab),
            District {
                kind: c6_core::DistrictKind::Campus,
                plot: PlotId::NONE,
            },
            Project(r.projects[0].kind),
        ]
        .into_iter()
        .enumerate()
        {
            let expected = if index < 3 {
                num(&data["bonuses"][index]) as i32
            } else {
                0
            };
            assert_eq!(
                schedule.yields(r, c, Some(item)).0.production,
                100 * expected,
                "{q} {item:?}"
            );
        }
        let factors = &data["military_q8"];
        assert_eq!(
            factors
                .as_array()
                .unwrap()
                .iter()
                .filter(|n| **n == 38)
                .count(),
            123
        );
        let investments = &data["invested_q8"];
        match q {
            1578 => assert_eq!(investments, &serde_json::json!({"75":143691})),
            1798 => assert_eq!(investments, &serde_json::json!({"54":-17920})),
            _ => assert!(investments.as_object().unwrap().is_empty()),
        }
        for def in &r.units {
            let n = usize::from(def.collection_index);
            let mut ctx = crate::modifiers::EvalContext::for_city(a, id);
            ctx.city.production = Some(Unit(def.kind));
            ctx.unit.target = Some(def.kind);
            let player = num(&ratings["production"]["unit_q8"][n]) as i32;
            assert_eq!(
                player,
                if def.kind == UnitKind::Builder {
                    255
                } else {
                    256
                }
            );
            assert_eq!(
                256 + crate::modifiers::production_bonus_q8(
                    r,
                    w.state(),
                    c6_rules::Channel::UnitProductionPercent,
                    &ctx
                ),
                player + num(&factors[n]) as i32,
                "{q} {}",
                def.key
            );
        }
        for key in ["forbidden_city", "ruhr_valley", "eiffel_tower"] {
            let wonder = r.wonders.iter().find(|d| d.key == key).unwrap();
            let item = Wonder {
                kind: wonder.kind,
                plot: PlotId::NONE,
            };
            let factor = num(&data["wonders"][key]) as i32;
            assert_eq!(factor, if key == "forbidden_city" { 256 } else { 281 });
            assert_eq!(
                economy::production_turns_q8(r, w.state(), c, item, 256, 0),
                Some((wonder.cost * 256 + factor - 1) / factor),
                "{q} {key}"
            );
        }
    }
    assert_eq!(counts, [3, 24, 1]);
}

#[test]
fn heartbeat_stacks_with_skyscrapers_before_brussels() {
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = add(&mut w, PlayerKind::Major);
    let city = found(&mut w, 0, 11);
    heartbeat(&mut w, a);
    let wonder = r.wonders.iter().find(|d| d.key == "eiffel_tower").unwrap();
    let item = ProductionItem::Wonder {
        kind: wonder.kind,
        plot: PlotId::new(12),
    };
    let steel = r.techs.iter().find(|d| d.key == "steel").unwrap();
    let card = r.policies.iter().find(|d| d.key == "skyscrapers").unwrap();
    let p = w.player_mut(a).unwrap();
    p.techs.insert(steel.kind.index());
    p.active_policies_mut().push(card.kind);
    order(&mut w, city, item);
    let brussels = minor(&mut w, CityState::Brussels);
    for (n, factor) in [(0, 319), (3, 319 * 294 / 256)] {
        if n > 0 {
            w.add_envoys(a, brussels, n);
        }
        let c = w.state().cities().get(city).unwrap();
        let prior = c.queue[0];
        let done = (prior.progress * 64 + i32::from(prior.fraction)) / 25;
        let left = wonder.cost * 256 - done;
        assert_eq!(
            economy::production_turns_q8(r, w.state(), c, item, 256, 0),
            Some((left + factor - 1) / factor)
        );
        economy::credit_production(&mut w, city, 100);
        let after = w.state().cities().get(city).unwrap().queue[0];
        assert_eq!(
            after.progress * 64 + i32::from(after.fraction),
            (done + factor) * 25
        );
    }
}

#[test]
fn to_arms_expiry_delays_training_until_the_next_credit() {
    use crate::progression::ages;
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = add(&mut w, PlayerKind::Major);
    let b = add(&mut w, PlayerKind::Major);
    let home = found(&mut w, 0, 11);
    let captured = found(&mut w, 0, 15);
    found(&mut w, 1, 66);
    w.set_world_era(Modern);
    for (actor, age) in [(a, Age::Heroic), (b, Age::Normal)] {
        w.edit_age(actor, |p| {
            p.age = age;
            p.dedications.insert(Dedication::ToArms as usize);
        });
    }
    let item = ProductionItem::Unit(UnitKind::Warrior);
    let turns = |s: &GameState, city| {
        economy::production_turns_q8(r, s, s.cities().get(city).unwrap(), item, 40 * 256, 0)
    };
    ages::advance(&mut w, c6_rules::Era::Atomic);
    assert_eq!(turns(w.state(), home), Some(2));
    assert_eq!(turns(w.state(), captured), Some(2));
    transfer(&mut w, captured, b, 100);
    assert_eq!(turns(w.state(), captured), Some(1));
    let new = found(&mut w, 0, 61);
    assert_eq!(turns(w.state(), new), Some(1));
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    order(&mut w, home, item);
    economy::credit_production(&mut w, home, 4000);
    let order = w.state().cities().get(home).unwrap().queue[0];
    assert_eq!(
        order.progress * 64 + i32::from(order.fraction),
        40 * 255 * 25
    );
    economy::credit_production(&mut w, home, 100);
    assert!(w.state().cities().get(home).unwrap().queue.is_empty());
}
