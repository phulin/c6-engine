use super::*;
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
    let (r, i) = stock_rules();
    let a = PlayerId::new(0);
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut cities = vec![];
    for c in pair["cities"].as_array().unwrap() {
        let plot = num(&c["plot"]);
        let owner = PlayerId::new(num(&rows[plot.to_string()]["original"]));
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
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
                crate::lifecycle::ownership::transfer(r, &mut w, city, a, 100);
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
        for (j, k) in [i.library, i.university, i.research_lab]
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
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.campus,
            plot,
        },
    );
    for k in [i.library, i.university] {
        economy::create_building(r, &mut w, city, k);
    }
    let cards = ratings["policies"]["slots"].as_array().unwrap();
    for key in ["five_year_plan", "rationalism", "military_research"] {
        assert!(cards.iter().any(|card| card["key"] == key));
        let k = r.policies.iter().find(|d| d.key == key).unwrap().kind;
        w.player_mut(a).unwrap().active_policies_mut().push(k);
        economy::building_policies::attach(r, &mut w, a, k);
    }
    assert_eq!(
        economy::district_adjacency_yields(r, w.state(), i.campus, plot).science,
        300
    );
    // No T210 assignment table. Hold non-Campus Science at zero and
    // supply content amenities for both observations.
    for t in ["210", "211"] {
        let mut jobs = vec![];
        if t == "211" {
            economy::create_building(r, &mut w, city, i.research_lab);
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
    let mut w = restored.world_mut(&mut log);
    assert_eq!(economy::city_output_whole(r, w.state(), city)[3], 28);
    w.edit_city(city, |c| c.refresh_power_demand(r));
    assert_eq!(economy::city_output_whole(r, w.state(), city)[3], 23);
}
