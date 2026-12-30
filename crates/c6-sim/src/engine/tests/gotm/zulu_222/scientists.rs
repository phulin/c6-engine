use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_rules::great_people::actions::Legacy;

#[test]
#[ignore = "requires GOTM 222 pair and ratings with building yield arrays"]
fn gotm_222_scientists_after_transfer() {
    let read = |name| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(name).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let rows = &ratings["production"]["science"];
    let r = stock_rules();
    let a = PlayerId::new(0);
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut cities = vec![];
    for c in pair["cities"].as_array().unwrap() {
        let plot = num(&c["plot"]);
        let owner = PlayerId::new(num(&rows[plot.to_string()]["original"]));
        let id = crate::lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        );
        cities.push((id, c));
    }
    // The timeline supplies recruitment dates. The effects are applied
    // between groups of acquisitions, without assigning activation turns.
    assert_eq!(ratings["newton"], 127);
    assert_eq!(ratings["einstein"], 193);
    for (lo, hi, bonus) in [
        (0, 127, Some(Legacy::Universities)),
        (128, 193, Some(Legacy::Laboratories)),
        (194, 211, None),
    ] {
        for &(city, row) in &cities {
            if row["founded"].is_null() && (lo..=hi).contains(&num(&row["appeared"])) {
                crate::lifecycle::ownership::transfer(&mut w, city, a, 100);
            }
        }
        if let Some(k) = bonus {
            w.retire_person(a, k);
        }
    }
    // Isolate each regular building grant from percentage and envoy
    // rows, even for cities without the building. No prospective power.
    for &(city, row) in &cities {
        w.edit_city(city, |c| c.luxury_amenities = 1);
        let expected = &rows[row["plot"].to_string()]["flat"];
        for (j, k) in [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
        ]
        .into_iter()
        .enumerate()
        {
            let y = economy::building_output(r, w.state(), city, k).unwrap();
            assert_eq!(
                y.science - r.building(k).yields.science,
                100 * num(&expected[j]) as i32,
                "{} {j}",
                row["plot"]
            );
        }
    }

    let &(city, row) = cities.iter().find(|(_, c)| c["plot"] == 2180).unwrap();
    let saved = &rows["2180"];
    assert_eq!(saved["occupied"], 0);
    for key in ["percent", "envoys"] {
        assert_eq!(saved[key], serde_json::json!([0, 0, 0]));
    }
    let history = report(&pair, row);
    let plot = PlotId::new(2033);
    w.transfer_territory(city, plot);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot,
        },
    );
    for k in [BuildingKind::Library, BuildingKind::University] {
        economy::create_building(&mut w, city, k);
    }
    let cards = ratings["policies"]["slots"].as_array().unwrap();
    for key in ["five_year_plan", "rationalism", "military_research"] {
        assert!(cards.iter().any(|card| card["key"] == key));
        let k = r.policies.iter().find(|d| d.key == key).unwrap().kind;
        w.player_mut(a).unwrap().active_policies_mut().push(k);
        economy::building_policies::attach(&mut w, a, k);
    }
    assert_eq!(
        economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, plot).science,
        300
    );
    // No T210 assignment table. Hold non-Campus Science at zero and
    // supply content amenities for both observations.
    for t in ["210", "211"] {
        let mut jobs = vec![];
        if t == "211" {
            economy::create_building(&mut w, city, BuildingKind::ResearchLab);
            assert_eq!(
                ratings["production"]["power"]["2180"]["loads"],
                serde_json::json!([])
            );
            for job in saved["worked"].as_array().unwrap() {
                let q = PlotId::new(num(job));
                w.transfer_territory(city, q);
                jobs.push(q);
            }
            assert_eq!(jobs.len(), 8);
        }
        w.edit_city(city, |c| {
            c.population = num(&history["Population"][t]) as u16;
            c.worked_plots = jobs;
            c.luxury_amenities = 4;
        });
        assert_eq!(economy::city_net_amenities(r, w.state(), city), 0);
        assert_eq!(
            economy::city_output_whole(r, w.state(), city)[3],
            num(&history["Science"][t]) as i32,
            "T{t}"
        );
    }
    let mut restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = restored.world_mut(&mut context);
    assert_eq!(economy::city_output_whole(r, w.state(), city)[3], 28);
    w.edit_city(city, |c| c.refresh_power_demand(r));
    assert_eq!(economy::city_output_whole(r, w.state(), city)[3], 23);
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with signed building changes"]
fn gotm_222_building_changes_after_slot_restoration() {
    use crate::WorldMut;
    use crate::{lifecycle, progression::government::Layout};
    let read = |name| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(name).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let rows = &ratings["production"]["science"];
    let r = stock_rules();
    let a = PlayerId::new(0);
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut cities = Vec::new();
    for c in pair["cities"].as_array().unwrap() {
        let plot = num(&c["plot"]);
        let owner = PlayerId::new(num(&rows[plot.to_string()]["original"]));
        let city = lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        );
        cities.push((city, plot, owner));
    }
    let card = |key| r.policies.iter().find(|d| d.key == key).unwrap();
    let attach = |w: &mut WorldMut<'_>, key| {
        let d = card(key);
        let p = w.player_mut(a).unwrap();
        p.civics.insert(d.prereq_civic.unwrap().index());
        p.active_policies_mut().push(d.kind);
        economy::building_policies::attach(w, a, d.kind);
    };
    // Supply effect states at the transfer boundaries. Recorded policy
    // occurrences cover only part of the active deck.
    for &(city, plot, owner) in &cities {
        if owner == a {
            continue;
        }
        match plot {
            1084 => {
                w.retire_person(a, Legacy::Universities);
            }
            2317 => {
                w.retire_person(a, Legacy::Laboratories);
            }
            2238 => {
                let plot = PlotId::new(2237);
                w.transfer_territory(city, plot);
                economy::complete_item(
                    &mut w,
                    city,
                    ProductionItem::District {
                        kind: DistrictKind::Campus,
                        plot,
                    },
                );
                assert!(
                    economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, plot)
                        .science
                        >= 400
                );
                for k in [BuildingKind::Library, BuildingKind::University] {
                    economy::create_building(&mut w, city, k);
                }
                attach(&mut w, "rationalism");
            }
            2408 => {
                let gov = r
                    .governments
                    .iter()
                    .find(|g| g.key == "fascism")
                    .unwrap()
                    .kind;
                w.player_mut(a).unwrap().change_government(gov, 208, None);
                attach(&mut w, "third_alternative");
            }
            2111 => {
                assert!(
                    !w.state()
                        .players()
                        .get(a)
                        .unwrap()
                        .has_policy_effects(card("third_alternative").kind)
                );
                w.player_mut(a).unwrap().set_policy_slots(&[]);
                attach(&mut w, "third_alternative");
                attach(&mut w, "military_research");
                attach(&mut w, "rationalism");
            }
            _ => {}
        }
        for site in match plot {
            1346 => &[1198, 1419][..],
            2602 => &[2528][..],
            _ => &[],
        } {
            let saved = &pair["end"]["plots"][*site as usize];
            let key = saved["wonder_type"]
                .as_str()
                .unwrap()
                .trim_start_matches("BUILDING_")
                .to_lowercase();
            let kind = r.wonders.iter().find(|d| d.key == key).unwrap().kind;
            let layout = Layout::before(r, w.state(), owner);
            w.complete_wonder(kind, city, PlotId::new(*site));
            layout.rebuild(&mut w);
        }
        lifecycle::ownership::transfer(&mut w, city, a, 100);
    }
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    assert_eq!(cities.len(), 28);
    let mut total = [0; 3];
    for &(city, plot, _) in &cities {
        let net = economy::city_net_amenities(r, w.state(), city);
        w.edit_city(city, |c| c.luxury_amenities -= net as i16);
        let saved = &rows[plot.to_string()];
        let pct = saved["percent"][0].as_i64().unwrap() as i32;
        assert_eq!(saved["percent"], serde_json::json!([pct, pct, pct]));
        let preview = |s: &GameState, k| economy::building_output(r, s, city, k).unwrap();
        for (n, k) in [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
        ]
        .into_iter()
        .enumerate()
        {
            let base = r.building(k).yields.science + 100 * num(&saved["flat"][n]) as i32;
            assert_eq!(
                preview(w.state(), k).science,
                base * (100 + pct) / 100,
                "{plot} {n}"
            );
        }
        let changes = saved["changes"].as_object().unwrap();
        assert_eq!(changes.len(), 10);
        for (key, row) in changes {
            let b = r.buildings.iter().find(|d| d.key == *key).unwrap();
            let y = preview(w.state(), b.kind);
            let delta = y - b.yields;
            let science = if b.kind == BuildingKind::ResearchLab {
                y.science * 100 / (100 + pct) - b.yields.science
            } else {
                delta.science
            };
            let expected = [0, 1, 2].map(|n: usize| row[n].as_i64().unwrap() as i32 * 100);
            assert_eq!(
                [delta.gold, science, delta.culture],
                expected,
                "{plot} {key}"
            );
        }
        // Both positive and negative city Culture occur. Compare raw ticks
        // before the display truncates the two sides of zero separately.
        let income = |s: &GameState| {
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city).income
        };
        let before = income(w.state());
        for site in ratings["production"]["sites"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v[0] == plot)
        {
            let key = site[2].as_str().unwrap();
            if matches!(key, "barracks" | "stable" | "armory" | "military_academy") {
                assert_eq!(site[3], 0);
                w.add_city_building(
                    city,
                    r.buildings.iter().find(|d| d.key == key).unwrap().kind,
                );
            }
        }
        let after = income(w.state());
        total[0] += after.gold - before.gold;
        total[1] += after.science - before.science;
        total[2] += after.culture - before.culture;
        if plot == 2238 {
            w.pillage_building(city, BuildingKind::University);
            w.pillage_building(city, BuildingKind::Library);
            assert_eq!(before.science - income(w.state()).science, 3 * 256);
        }
    }
    assert_eq!(total, [16 * 256, 10 * 256, -2 * 256]);
}
