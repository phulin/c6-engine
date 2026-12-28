//! GOTM 226. Run with C6_GOTM_JSON pointing at the 782811 / 785829 extraction.
use super::*;
use crate::{SimRuntime, economy};
use c6_rules::Difficulty;

fn through_third_founding() -> (Value, GameState, Vec<c6_core::CityId>) {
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
        .take(3)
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
    for turn in 2..=49 {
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
                    23..=38 => (turn - 23) * 200,
                    _ => (turn - 39) * 200,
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
        if turn == 49 {
            break;
        }
        // First possible hidden population payment. Three citizens work
        // nine food and consume six, so 30 stored fills the 33 food bar.
        // Supply a nearly complete order. No queue history was recorded.
        if turn == 38 {
            let capital = cities[0];
            assert_eq!(economy::food_threshold_hundredths(3), 3300);
            assert_eq!(w.state().cities().get(capital).unwrap().food_stored, 3000);
            ready_settler(&mut w, capital);
        }
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            let completed = economy::settle_city_activation(r, &mut w, &rt, id);
            if turn == 38 && id == cities[0] {
                assert_eq!(completed, Some(ProductionItem::Unit(i.settler)));
            }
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
        if matches!(turn, 2 | 12 | 45) {
            let entry = &pair["cities"][cities.len()];
            assert_eq!(entry["founded"], turn);
            let site = PlotId::new(num(&entry["plot"]));
            let settler = if turn == 45 {
                let reports = &w.state().players().get(actor).unwrap().training_reports;
                let &[(city, kind, unit)] = reports.as_slice() else {
                    panic!("expected one training report")
                };
                assert_eq!((city, kind), (cities[0], i.settler));
                // Supply the recorded destination without simulating travel.
                w.move_unit(unit, site);
                unit
            } else {
                crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None)
            };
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
    (pair, s, cities)
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_growth() {
    let (pair, mut s, cities) = through_third_founding();
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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

fn ready_settler(w: &mut c6_state::WorldMut<'_>, city: c6_core::CityId) {
    let (r, i) = stock_rules();
    let item = ProductionItem::Unit(i.settler);
    economy::can_produce(r, w.state(), city, item).unwrap();
    let cost = economy::city_production_cost_hundredths(
        r,
        w.state(),
        w.state().cities().get(city).unwrap(),
        item,
    );
    economy::queue::place_order(
        r,
        w,
        city,
        c6_state::ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    w.edit_city(city, |c| {
        c.production_overflow = 0;
        c.overflow_fraction = 0;
        c.queue[0].progress = cost - 100;
    });
}

#[test]
fn gotm_226_settler_payment_sequence() {
    use c6_state::Delta;
    let (r, i) = stock_rules();
    let board = Board::new(10, 10, false, Terrain::Grassland);
    let mut base = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = base.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(actor)
        .unwrap()
        .set_leader(Some(Leader::MansaMusa));
    let site = PlotId::new(55);
    let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None);
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, actor, settler, site, String::new());
    let item = ProductionItem::Unit(i.settler);
    assert!(economy::can_produce(r, w.state(), city, item).is_err());
    w.edit_city(city, |c| {
        c.population = 4;
        c.food_stored = 3000;
    });
    economy::reassign_citizens(r, &mut w, city);

    for purchase in [true, false] {
        let mut s = base.clone();
        if !purchase {
            ready_settler(&mut s.world_mut(&mut log), city);
        }
        let rt = SimRuntime::rebuild(&s);
        log.clear();
        let mut w = s.world_mut(&mut log);
        if purchase {
            economy::purchase(r, &mut w, &rt, city, item);
        } else {
            assert_eq!(
                economy::credit_production(r, &mut w, &rt, city, 200),
                Some(item)
            );
        }
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            (c.population, c.food_stored, c.worked_plots.len()),
            (3, 3000, 3)
        );
        // With an empty follow-up queue, the last city edit is the
        // population payment and worker reassignment.
        let deltas = log.entries();
        let payment = deltas
            .iter()
            .rposition(|d| matches!(d, Delta::CityChanged { city: id } if *id == city))
            .unwrap();
        let creation = deltas
            .iter()
            .position(|d| matches!(d, Delta::UnitSpawned { .. }))
            .unwrap();
        assert_eq!(payment < creation, purchase, "{deltas:?}");
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_food_projection() {
    // T50 changes the second city's non-food income. Continue with no
    // further orders to check the payment's prediction for natural growth.
    let (pair, mut s, cities) = through_third_founding();
    let (r, _) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for turn in 50..=61 {
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            economy::settle_city_activation(r, &mut w, &rt, id);
        }
        w.set_turn(turn);
        let row = &pair["turns"][(turn - 1) as usize];
        for (index, &id) in cities.iter().enumerate() {
            let city = w.state().cities().get(id).unwrap();
            let entity = pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["uid"] == pair["cities"][index]["uid"])
                .unwrap();
            assert_eq!(
                row["population"][index], city.population,
                "T{turn} city {index}"
            );
            let food = economy::city_yields(r, w.state(), id).food;
            assert_eq!(
                entity["Food"][turn.to_string()],
                food / 100,
                "T{turn} city {index}"
            );
        }
    }
}
