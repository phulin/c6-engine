//! GOTM 226. Run with C6_GOTM_JSON pointing at the 782811 / 785829 extraction.
use super::*;
use crate::{SimRuntime, economy};
use c6_rules::Difficulty;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_growth() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(pair["seat"]["leader"], "LEADER_MANSA_MUSA");
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    for (n, q) in pair["start"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if let Some(key) = q["r"].as_str() {
            let key = key.strip_prefix("RESOURCE_").unwrap();
            let k = r
                .resources
                .iter()
                .find(|k| k.key.eq_ignore_ascii_case(key))
                .unwrap_or_else(|| panic!("{key}"));
            w.set_resource(PlotId::new(n as u32), k.kind);
        }
    }

    // The summary samples precede activation. Settlement dates are recorded.
    // Other inputs below form a controlled explanation, not a command log.
    let entities: Vec<_> = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .take(2)
        .map(|city| {
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["uid"] == city["uid"])
                .unwrap()
        })
        .collect();
    let mut cities = vec![];
    for turn in 2..=44 {
        w.set_turn(turn);
        if turn >= 3 {
            let index = (turn - 1) as usize;
            let row = &pair["turns"][index];
            assert_eq!(row["turn"], turn);
            let pops = cities
                .iter()
                .map(|&id| w.state().cities().get(id).unwrap().population)
                .collect::<Vec<_>>();
            assert_eq!(row["population"], serde_json::json!(pops), "T{turn}");
            for (&id, entity) in cities.iter().zip(&entities) {
                let y = economy::city_yields(r, w.state(), id);
                let key = turn.to_string();
                for (name, amount) in [
                    ("Food", y.food),
                    ("Culture", y.culture),
                    ("Faith", y.faith),
                    ("Science", y.science),
                ] {
                    assert_eq!(
                        entity[name][&key],
                        amount / 100,
                        "T{turn} {} {name}",
                        entity["plot"]
                    );
                }
            }
            let income =
                economy::treasury::income_with_production(r, i, w.state(), actor, |_, _, _, _| {});
            for (graph, rate) in [
                ("FAITHPERTURN", income.faith),
                ("CULTURE", income.culture),
                ("SCIENCEPERTURN", income.science),
            ] {
                let sample = &pair["graphs"][graph][index];
                assert_eq!(sample[0], turn);
                assert_eq!(
                    sample[1].as_f64().unwrap() * 256.,
                    rate as f64,
                    "T{turn} {graph}"
                );
            }
            // Internal control checks. The save has no per-turn worker log.
            let capital = cities[0];
            let c = w.state().cities().get(capital).unwrap();
            assert_eq!(economy::city_housing(r, w.state(), capital), 6);
            assert_eq!(
                economy::city_yields(r, w.state(), capital).food,
                600 + 100 * i32::from(c.population)
            );
            assert_eq!(
                c.food_stored,
                match turn {
                    3..=5 => (turn - 3) * 500,
                    6..=11 => (turn - 6) * 400,
                    12..=22 => (turn - 12) * 300,
                    _ => (turn - 23) * 200,
                } as i32
            );
            if matches!(turn, 10 | 21 | 23) {
                let mut worked = c.worked_plots.clone();
                worked.sort();
                let expected = match turn {
                    10 => vec![2975, 3061],
                    21 => vec![2891, 2975, 3061],
                    _ => vec![2891, 2975, 3060, 3061],
                };
                assert_eq!(
                    worked,
                    expected.into_iter().map(PlotId::new).collect::<Vec<_>>()
                );
            }
            if turn >= 13 {
                let id = cities[1];
                assert_eq!(economy::city_housing(r, w.state(), id), 5);
            }
        }
        if turn == 44 {
            break;
        }
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            economy::settle_city_activation(r, &mut w, &rt, id);
        }
        // Capital building count stays one. The second city's first
        // building coincides with a culture increase and a 240 gold
        // difference relative to the preceding turn's treasury change.
        if turn == 34 {
            let gold = &pair["graphs"]["TOTALGOLD"];
            let balance = |i: usize| gold[i - 1][1].as_f64().unwrap();
            assert_eq!(2.0 * balance(34) - balance(33) - balance(35), 240.0);
            assert_eq!(entities[0]["BuildingsConstructed"]["35"], 1);
            let second = entities[1];
            assert_eq!(second["BuildingsConstructed"]["34"], 0);
            assert_eq!(second["BuildingsConstructed"]["35"], 1);
            assert_eq!(second["BuildingsBuiltByType"]["BUILDING_MONUMENT"], 1);
            economy::create_building(r, &mut w, cities[1], i.monument);
        }
        if turn == 36 {
            // At one gross surplus food before happiness, natural growth
            // cannot fill the 33 food bar in thirteen activations.
            let before = w.state().cities().get(cities[1]).unwrap();
            assert_eq!(before.population, 3);
            let food = (before.food_stored, before.food_fraction);
            assert!(food.0 < economy::food_threshold_hundredths(3));
            assert_eq!(pair["turns"][35]["stats"]["GoodyHutsPopped"], 1);
            // Test the Survivors population reward from a nearby opening village.
            // Neither the site, entering unit nor the RNG stream was recorded.
            assert_eq!(pair["start"]["plots"][2884]["im"], "IMPROVEMENT_GOODY_HUT");
            let hut = PlotId::new(2884);
            w.place_village(hut);
            let u = crate::world::spawn_unit(r, &mut w, actor, i.warrior, hut, None);
            *w.gameplay_rng() = (0..1000)
                .map(c6_core::StockRng::from_seed)
                .find(|rng| {
                    let mut rng = *rng;
                    rng.below(5600) / 800 == 5 && rng.below(100) < 40
                })
                .unwrap();
            assert!(crate::movement::villages::enter(r, &mut w, hut, u));
            let after = w.state().cities().get(cities[1]).unwrap();
            assert_eq!(after.population, 4);
            assert_eq!((after.food_stored, after.food_fraction), food);
        }
        // Isolate the food contribution of the unimproved floodplain
        // Sugar. Its final owner is known, its acquisition date is not.
        if turn == 43 {
            let sugar = PlotId::new(3054);
            assert_eq!(pair["start"]["plots"][3054]["r"], "RESOURCE_SUGAR");
            assert_eq!(pair["end"]["plots"][3054]["oc"], pair["cities"][1]["id"]);
            crate::climate::coast::claim(r, &mut w, cities[1], sugar);
            economy::reassign_citizens(r, &mut w, cities[1]);
        }
        if matches!(turn, 2 | 12) {
            let entry = &pair["cities"][cities.len()];
            assert_eq!(entry["founded"], turn);
            let site = PlotId::new(num(&entry["plot"]));
            let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None);
            cities.push(crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                actor,
                settler,
                site,
                String::new(),
            ));
            economy::reconcile_luxury_amenities(r, &mut w);
        }
    }
    // Separate end-map observation, evaluated at base mine technology.
    let mine = PlotId::new(2887);
    let q = &pair["end"]["plots"][2887];
    assert_eq!(q["im"], "IMPROVEMENT_MINE");
    assert_eq!(q["oc"], pair["cities"][1]["id"]);
    assert_eq!(w.state().board().city_owner(mine), Some(cities[1]));
    w.set_improvement(mine, i.mine);
    for viewer in [None, Some(actor), Some(PlayerId::new(1))] {
        let y = economy::plot_yields(r, w.state(), mine, viewer);
        assert_eq!((y.production, y.gold), (100, 400));
    }
}
