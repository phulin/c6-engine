use super::*;
use crate::lifecycle::{apply_found_city, ownership::transfer};
use c6_state::WorldMut;

fn read(name: &str) -> Value {
    serde_json::from_reader(std::fs::File::open(std::env::var(name).unwrap()).unwrap()).unwrap()
}

fn found(w: &mut WorldMut<'_>, owner: u32, q: u32) -> c6_core::CityId {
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

fn restore_wonder(w: &mut WorldMut<'_>, pair: &Value, city: c6_core::CityId, q: u32) {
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
