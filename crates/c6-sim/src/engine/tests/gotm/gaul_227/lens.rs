//! Compare recorded sources and lifetime credits separately from the live lens.
use super::*;
use c6_core::CityId;
use c6_state::works::Venue;

pub(super) fn check(pair: &Value, w: &mut WorldMut<'_>, cities: &[(CityId, &Value)]) {
    let (r, i) = stock_rules();
    for (n, key) in [(0, "BUILDING_MUSEUM_ART"), (2, "BUILDING_MUSEUM_ARTIFACT")] {
        let (city, record) = cities[n];
        let site = num(&record["live_buildings"][key]);
        districts::complete(w, city, record, i.theater_square, site);
        w.edit_city(city, |c| {
            let Venue::Building(k) = c.works[0].slot.venue else {
                panic!()
            };
            c.building_plots.push((k, PlotId::new(site)));
        });
    }
    let s = w.state();
    let mut sources = 0;
    for &(city, record) in cities {
        let mut total = 0;
        let center = num(&record["plot"]);
        for row in pair["free_sources"][center.to_string()].as_array().unwrap() {
            let plot = PlotId::new(num(&row[3]));
            let expected = num(&row[0]) as i32 * 3 / 256;
            if expected == 0 {
                // A former source at 3094 now belongs to 2924.
                assert_ne!(s.board().city_owner(plot), Some(city));
                continue;
            }
            assert_eq!(s.board().city_owner(plot), Some(city));
            assert_eq!(
                economy::power::free_power_at_plot(r, s, plot),
                expected,
                "{plot:?}"
            );
            total += expected;
            sources += 1;
        }
        assert_eq!(
            total,
            economy::power::free_power(r, s, s.cities().get(city).unwrap())
        );
    }
    assert_eq!(sources, 40);
    let lens = |q| culture::tourism_at(r, s, PlotId::new(q));
    // Extra green Tourism on each source, including the two distant farms.
    // Neither the green contribution nor either distant resort is recorded.
    for (q, amount) in [
        (2675, 14),
        (2426, 9),
        (2341, 9),
        (2594, 9),
        (2835, 2),
        (2752, 5),
    ] {
        assert_eq!(lens(q), amount, "{q}");
        assert!(pair["attractions"][q.to_string()].is_null());
    }
    // Separate rounding for the Aquatics Center and the wonder itself.
    assert_eq!([lens(3255), lens(3339), lens(3423)], [16, 11, 12]);
    assert_eq!([lens(3173), lens(3006)], [28, 12]);
    assert_eq!(lens(3427), 4 + 39); // walls plus 27 modified free power
    history(pair, s, cities);
}

fn history(pair: &Value, closing: &GameState, cities: &[(CityId, &Value)]) {
    let (r, i) = stock_rules();
    let mut state = opening(pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let mut wonders = Vec::new();
    // Only the Tourism hosts and their attractions matter to this control.
    for &(id, c) in cities {
        let host = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
        assert_eq!(id, host);
        for row in c["wonders"].as_array().unwrap() {
            let plot = PlotId::new(num(&row["plot"]));
            let kind = closing.completed_wonder_at(plot).unwrap();
            let moment = pair["gaul_moments"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| {
                    m["kind"].as_str().unwrap().ends_with("_ERA_WONDER")
                        && m["extra"][0][1] == r.wonder(kind).collection_index
                })
                .unwrap();
            w.transfer_territory(id, plot);
            wonders.push((num(&moment["turn"]), id, plot, kind));
        }
    }
    assert_eq!(wonders.len(), 10);
    for (n, q) in [(0, 3173), (2, 3006)] {
        let (id, c) = cities[n];
        districts::complete(&mut w, id, c, i.theater_square, q);
        let Venue::Building(k) = closing.cities().get(id).unwrap().works[0].slot.venue else {
            panic!()
        };
        w.add_city_building(id, k);
        w.edit_city(id, |city| city.building_plots.push((k, PlotId::new(q))));
    }
    let actions = pair["actions"].as_array().unwrap();
    let date = |key: &str| num(&actions.iter().find(|a| a[2] == key).unwrap()[0]);
    let eras = [
        Era::Classical,
        Era::Medieval,
        Era::Renaissance,
        Era::Industrial,
        Era::Modern,
        Era::Atomic,
        Era::Information,
        Era::Future,
    ];
    let transitions: Vec<_> = actions
        .iter()
        .filter(|a| a[1] == "ERA_CHANGED")
        .map(|a| num(&a[0]))
        .zip(eras)
        .collect();
    let computers = date("TECH_COMPUTERS");
    let government = date("GOVERNMENT_SYNTHETIC_TECHNOCRACY");
    let environment = date("CIVIC_ENVIRONMENTALISM");
    assert_eq!((computers, government, environment), (200, 208, 214));
    let credit = |s: &GameState, q: PlotId| {
        s.players()
            .get(A)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|l| l.plot == q)
            .map_or(0, |l| l.lifetime)
    };
    for t in 50..=221 {
        w.set_turn(t);
        if t == computers {
            w.player_mut(A).unwrap().insert_tech(i.computers);
        }
        if t == environment {
            let k = r
                .civics
                .iter()
                .find(|k| k.key == "environmentalism")
                .unwrap()
                .kind;
            w.player_mut(A).unwrap().insert_civic(k);
        }
        culture::settle_tourism(r, &mut w, A);
        if let Some(&(_, era)) = transitions.iter().find(|(turn, _)| *turn == t) {
            w.player_mut(A).unwrap().set_era(era);
        }
        if t == government {
            w.player_mut(A)
                .unwrap()
                .set_government(closing.players().get(A).unwrap().government);
        }
        for &(_, id, plot, kind) in wonders.iter().filter(|(turn, ..)| *turn == t) {
            w.complete_wonder(kind, id, plot);
        }
        // Supply the final works immediately after each extraction, and
        // the complete Landscape set before the first +20 report.
        for n in [0, 2] {
            let id = cities[n].0;
            for work in &closing.cities().get(id).unwrap().works {
                if work.artifact.as_ref().map_or(194, |a| a.turn) == t {
                    w.edit_works(id, |works| works.push(work.clone()));
                }
            }
        }
    }
    let mut residuals = vec![];
    for q in wonders
        .iter()
        .map(|row| row.2)
        .chain([3173, 3006].map(PlotId::new))
    {
        let saved = num(&pair["attractions"][q.raw().to_string()][0]) as i32;
        let difference = saved - credit(w.state(), q);
        if difference != 0 {
            residuals.push((q.raw(), difference));
        }
    }
    // Leave the undated Aquatics Center out of the historical inputs.
    // Each of its qualifying wonders has 17 two-point credits left.
    residuals.sort_unstable();
    assert_eq!(residuals, [(3255, 34), (3339, 34)]);
}
