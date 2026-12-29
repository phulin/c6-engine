use super::*;
use crate::lifecycle::{apply_found_city, ownership::transfer};
use c6_state::WorldMut;

pub(super) fn read(name: &str) -> Value {
    serde_json::from_reader(std::fs::File::open(std::env::var(name).unwrap()).unwrap()).unwrap()
}

pub(super) fn found(w: &mut WorldMut<'_>, owner: u32, q: u32) -> c6_core::CityId {
    let (r, i) = stock_rules();
    apply_found_city(
        r,
        i,
        w,
        PlayerId::new(owner),
        UnitId::NONE,
        PlotId::new(q),
        String::new(),
    )
}

pub(super) fn restore_wonder(w: &mut WorldMut<'_>, pair: &Value, city: c6_core::CityId, q: u32) {
    let key = &pair["end"]["plots"][q as usize]["wonder_type"];
    let k = stock_rules()
        .0
        .wonders
        .iter()
        .find(|d| format!("BUILDING_{}", d.key.to_uppercase()) == *key)
        .unwrap()
        .kind;
    w.transfer_territory(city, PlotId::new(q));
    w.complete_wonder(k, city, PlotId::new(q));
}

#[test]
#[ignore = "requires GOTM 222 pair with city histories"]
fn gotm_222_chichen_itza_first_job() {
    let pair = read("C6_GOTM_222");
    let (r, _) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let city = found(&mut w, 3, 1454);
    let row = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 1454)
        .unwrap();
    assert_eq!(row["appeared"], 180);
    w.set_turn(180);
    w.edit_city(city, |c| {
        c.population = num(&row["population"]["181"]) as u16
    });
    restore_wonder(&mut w, &pair, city, 1380);
    for (q, key) in [(1381, "coal"), (1528, "amber")] {
        let d = r.resources.iter().find(|d| d.key == key).unwrap();
        for t in ["start", "end"] {
            assert_eq!(
                pair[t]["plots"][q as usize]["r"],
                format!("RESOURCE_{}", key.to_uppercase())
            );
        }
        if let Some(k) = d.reveal_tech {
            w.player_mut(a).unwrap().insert_tech(k);
        }
        w.set_resource(PlotId::new(q), d.kind);
    }
    // Before Mine restoration the Coal hill scores five and the Amber
    // rainforest four. The inherited wonder would raise Amber to seven.
    transfer(r, &mut w, city, a, 50);
    let jobs = &w.state().cities().get(city).unwrap().worked_plots;
    assert_eq!(jobs[0], PlotId::new(1381));
    assert!(jobs.contains(&PlotId::new(1528)));
    assert_eq!(
        economy::plot_yields(r, w.state(), PlotId::new(1528), Some(a)).culture,
        300
    );
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with Citizens and District vectors"]
fn gotm_222_marshes_before_potala() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let rows = &ratings["production"]["science"];
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let palace = found(&mut w, 4, 2602);
    let host = found(&mut w, 4, 2532);
    let city = found(&mut w, 4, 2238);
    restore_wonder(&mut w, &pair, palace, 2528);
    restore_wonder(&mut w, &pair, host, 2606);
    let zone = r
        .districts
        .iter()
        .find(|d| d.key == "industrial_zone")
        .unwrap()
        .kind;
    for (q, kind) in [(2237, i.campus), (2311, zone), (2310, i.commercial_hub)] {
        let plot = PlotId::new(q);
        w.transfer_territory(city, plot);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District { kind, plot },
        );
    }
    for k in [i.library, i.university] {
        economy::create_building(r, &mut w, city, k);
    }
    let fascism = r
        .governments
        .iter()
        .find(|g| g.key == "fascism")
        .unwrap()
        .kind;
    w.player_mut(a)
        .unwrap()
        .change_government(fascism, 208, None);
    // Supply active cards at the two relevant boundaries. Rationalism
    // must already be attached when the Campus is copied.
    for key in ["rationalism", "five_year_plan"] {
        let d = r.policies.iter().find(|d| d.key == key).unwrap();
        let mut p = w.player_mut(a).unwrap();
        p.insert_civic(d.prereq_civic.unwrap());
        p.active_policies_mut().push(d.kind);
        economy::building_policies::attach(r, &mut w, a, d.kind);
    }
    transfer(r, &mut w, city, a, 50);
    let mut marshes = vec![];
    let mut campuses = 0;
    for row in pair["cities"].as_array().unwrap() {
        let center = num(&row["plot"]);
        let data = &rows[center.to_string()];
        if let Some(pct) = data["adjacency_percent"].as_i64() {
            assert_eq!(pct, 0);
            campuses += 1;
        }
        let jobs: Vec<_> = data["worked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| PlotId::new(num(q)))
            .collect();
        let tiles: Vec<_> = jobs
            .iter()
            .copied()
            .filter(|&p| w.state().board().feature(p) == Feature::Marsh)
            .collect();
        if tiles.is_empty() {
            continue;
        }
        let id = if center == 2238 {
            city
        } else {
            found(&mut w, 0, center)
        };
        for &plot in &tiles {
            w.transfer_territory(id, plot);
        }
        marshes.extend(tiles);
        if id == city {
            for &plot in &jobs {
                w.transfer_territory(id, plot);
            }
            w.edit_city(city, |c| {
                c.set_loyalty_q8(num(&data["loyalty_q8"]) as i32);
                c.population = num(&row["pop"]) as u16;
                c.worked_plots = jobs;
            });
        }
    }
    assert_eq!((marshes.len(), campuses), (5, 21));
    let net = economy::city_net_amenities(r, w.state(), city);
    w.edit_city(city, |c| c.luxury_amenities -= net as i16);
    let output =
        |s: &GameState| economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city);
    let history = report(
        &pair,
        pair["cities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["plot"] == 2238)
            .unwrap(),
    );
    let before = output(w.state());
    let yields = |s: &GameState| {
        marshes
            .iter()
            .map(|&q| economy::plot_yields(r, s, q, Some(a)))
            .collect::<Vec<_>>()
    };
    let previous = yields(w.state());
    assert_eq!(before.income.science, 19 * 256 + 128);
    assert_eq!(history["Science"]["210"], 19);
    transfer(r, &mut w, host, a, 50);
    let after = output(w.state());
    assert_eq!(after.income.science, 23 * 256 + 128);
    assert_eq!(history["Science"]["211"], 23);
    assert_eq!(after.production_q8 - before.production_q8, 2 * 256);
    for (old, new) in previous.into_iter().zip(yields(w.state())) {
        assert_eq!(new - old, c6_core::Yields::whole(0, 1, 0, 2, 0, 0));
    }
    transfer(r, &mut w, palace, a, 50);
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(output(&restored).income.science, 15 * 256 + 128);
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with separate worker vectors"]
fn gotm_222_locked_specialists_and_population_threshold() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let rows = &ratings["production"]["science"];
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let palace = found(&mut w, 4, 2602);
    let host = found(&mut w, 4, 2532);
    restore_wonder(&mut w, &pair, palace, 2528);
    restore_wonder(&mut w, &pair, host, 2606);
    let centers = [1833, 1762, 1543];
    let records = centers.map(|q| {
        pair["cities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["plot"] == q)
            .unwrap()
    });
    let graphs = records.map(|c| report(&pair, c));
    assert_eq!(
        graphs[0]["BuildingsBuiltByType"],
        serde_json::json!({"BUILDING_LIBRARY":1,"BUILDING_UNIVERSITY":1})
    );
    assert_eq!(
        graphs[1]["BuildingsBuiltByType"],
        serde_json::json!({"BUILDING_ZOO":1})
    );
    assert_eq!(graphs[1]["BuildingsConstructed"]["204"], 13);
    assert_eq!(graphs[1]["BuildingsConstructed"]["205"], 14);
    let cities = centers.map(|q| {
        let id = found(&mut w, 5, q);
        transfer(r, &mut w, id, a, 100);
        id
    });
    for (j, &city) in cities.iter().enumerate() {
        let record = records[j];
        let data = &rows[centers[j].to_string()];
        assert_eq!(data["worked"], data["locked"]);
        assert_eq!(data["envoys"], serde_json::json!([0, 0, 0]));
        for d in record["districts"].as_array().unwrap() {
            let plot = PlotId::new(num(&d["plot"]));
            let kind = r
                .districts
                .iter()
                .find(|k| {
                    d["type"]
                        == format!(
                            "DISTRICT_{}",
                            k.key.trim_end_matches("_square").to_uppercase()
                        )
                })
                .unwrap()
                .kind;
            w.transfer_territory(city, plot);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                city,
                ProductionItem::District { kind, plot },
            );
        }
        let buildings: &[&str] = match j {
            0 => &["library"],
            1 => &[
                "library",
                "amphitheater",
                "museum_artifact",
                "zoo",
                "military_academy",
            ],
            _ => &["military_academy"],
        };
        for key in buildings {
            let kind = r.buildings.iter().find(|b| b.key == *key).unwrap().kind;
            economy::create_building(r, &mut w, city, kind);
        }
        // The save has a full set of locks only at submission. Hold the
        // other jobs fixed for the growth control, leaving Marsh 1686 open.
        let mut jobs = vec![];
        for job in data["locked"].as_array().unwrap() {
            let q = num(job);
            let p = PlotId::new(q);
            w.transfer_territory(city, p);
            if q != 1686 {
                jobs.push(p);
            }
        }
        w.edit_city(city, |c| {
            c.population = num(&graphs[j]["Population"]["210"]) as u16;
            assert_eq!(jobs.len(), usize::from(c.population));
            c.locked_plots = jobs.clone();
            c.worked_plots = jobs;
        });
        let net = economy::city_net_amenities(r, w.state(), city);
        w.edit_city(city, |c| c.luxury_amenities += 1 - net as i16);
    }
    assert_eq!(pair["end"]["plots"][1614]["r"], "RESOURCE_IRON");
    w.set_resource(PlotId::new(1614), i.iron);
    w.player_mut(a).unwrap().insert_revealed_resource(i.iron);
    let fascism = r
        .governments
        .iter()
        .find(|g| g.key == "fascism")
        .unwrap()
        .kind;
    w.player_mut(a)
        .unwrap()
        .change_government(fascism, 208, None);
    for key in ["five_year_plan", "rationalism", "military_research"] {
        let d = r.policies.iter().find(|d| d.key == key).unwrap();
        let mut player = w.player_mut(a).unwrap();
        player.insert_civic(d.prereq_civic.unwrap());
        player.active_policies_mut().push(d.kind);
        economy::building_policies::attach(r, &mut w, a, d.kind);
    }
    let science = |s: &GameState| {
        cities.map(|city| {
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city)
                .income
                .science
        })
    };
    let whole = |s: &GameState| science(s).map(|n| n >> 8);
    let observed = |turn: &str| graphs.map(|g| num(&g["Science"][turn]) as i64);
    assert_eq!(whole(w.state()), observed("210"));
    assert_eq!(graphs[0]["BuildingsConstructed"]["210"], 8);
    assert_eq!(graphs[0]["BuildingsConstructed"]["211"], 9);
    transfer(r, &mut w, host, a, 50);
    assert_eq!(whole(w.state()), [11, 19, 8]);
    economy::create_building(r, &mut w, cities[0], i.university);
    assert_eq!(whole(w.state()), [15, 19, 8]);
    let city = cities[1];
    assert_eq!(graphs[1]["Population"]["211"], 15);
    crate::progression::religion::benefits::change_population(r, &mut w, city, 15);
    let marsh = PlotId::new(1686);
    assert_eq!(
        w.state().cities().get(city).unwrap().worked_plots.last(),
        Some(&marsh)
    );
    assert_eq!(
        economy::citizens::next_lock(r, w.state(), a, city, marsh),
        Some(1)
    );
    economy::citizens::lock(r, &mut w, city, marsh, 1);
    assert_eq!(whole(w.state()), observed("211"));
    assert_eq!(science(w.state())[1], 23 * 256 + 128);
    let managed = economy::citizens::managed_plots(r, w.state(), a, city).unwrap();
    for (q, n) in [(1836, 1), (1761, 2)] {
        let job = managed.iter().find(|j| j.plot == PlotId::new(q)).unwrap();
        assert_eq!((job.workers, job.locked, job.capacity), (n, n, n));
    }
    transfer(r, &mut w, palace, a, 50);
    assert_eq!(whole(w.state()), [14, 18, 6]);
    // Controlled loss of the sole Campus slot, after the observed state.
    w.pillage_building(city, i.library);
    let campus = PlotId::new(1836);
    let reset = economy::citizens::next_lock(r, w.state(), a, city, campus).unwrap();
    assert_eq!(reset, 0);
    economy::citizens::lock(r, &mut w, city, campus, reset);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.locked_plots.len(), 14);
    assert!(!c.worked_plots.contains(&campus));
    assert_eq!(whole(w.state()), [14, 14, 6]);
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with separate worker vectors"]
fn gotm_222_automatic_jobs_at_last_conquest() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let record = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 2602)
        .unwrap();
    let data = &ratings["production"]["science"]["2602"];
    assert_eq!(data["locked"], serde_json::json!([]));
    let (r, _) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    found(&mut w, 0, 1578);
    let city = found(&mut w, 4, 2602);
    capital_sites(&mut w, &pair, record, city);
    assert_eq!(report(&pair, record)["Population"]["211"], 1);
    crate::lifecycle::ownership::transfer_at_population(r, &mut w, city, a, 50, 8);
    let c = w.state().cities().get(city).unwrap();
    assert!(c.locked_plots.is_empty());
    assert_eq!(c.worked_plots[0], PlotId::new(2601));
    let mut actual = c.worked_plots.clone();
    let mut expected = data["worked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| PlotId::new(num(q)))
        .collect::<Vec<_>>();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

pub(super) fn capital_sites(
    w: &mut WorldMut<'_>,
    pair: &Value,
    record: &Value,
    city: c6_core::CityId,
) {
    let (r, i) = stock_rules();
    let a = PlayerId::new(0);
    for (index, tile) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if tile["o"] != 0 || tile["oc"] != record["id"] {
            continue;
        }
        let plot = PlotId::new(index as u32);
        w.transfer_territory(city, plot);
        if let Some(resource) = r
            .resources
            .iter()
            .find(|d| tile["r"] == format!("RESOURCE_{}", d.key.to_uppercase()))
        {
            w.set_resource(plot, resource.kind);
            if let Some(k) = resource.reveal_tech {
                w.player_mut(a).unwrap().insert_tech(k);
            }
        }
        if tile["im"] == "IMPROVEMENT_QUARRY" {
            w.set_improvement(plot, i.quarry);
        }
    }
    for d in record["districts"].as_array().unwrap() {
        let plot = PlotId::new(num(&d["plot"]));
        let kind = if d["type"] == "DISTRICT_IKANDA" {
            i.encampment
        } else {
            r.districts
                .iter()
                .find(|k| d["type"] == format!("DISTRICT_{}", k.key.to_uppercase()))
                .unwrap()
                .kind
        };
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
    }
    for key in ["library", "university", "shrine", "temple", "synagogue"] {
        let kind = r.buildings.iter().find(|b| b.key == key).unwrap().kind;
        economy::create_building(r, w, city, kind);
    }
    for q in [2528, 2677] {
        restore_wonder(w, pair, city, q);
    }
}
