//! The last recorded launch from Tawdenni to Vatican City is also the first.
use super::*;
use crate::economy::trade;
use crate::world::spawn_unit;
use c6_core::Yields;
mod merchants;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_tawdenni() {
    through_t90();
}

fn through_t90() -> (Value, GameState, CityId) {
    let (pair, mut state, cities) = controlled_growth(69);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let origin = cities[1];
    let entry = &pair["cities"][1];
    let history = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == entry["uid"])
        .unwrap();

    // The city name, district type and itinerary are checked separately by
    // observations_226.py. Only one seat-eight district completion is recorded.
    let completions = pair["ownership"]["TOTALDISTRICTSBUILT"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["seat"] == 8)
        .collect::<Vec<_>>();
    assert_eq!(
        completions,
        [&serde_json::json!({"seat":8,"turn":35,"count":1})]
    );
    for plot in [2212, 2296] {
        assert_eq!(pair["end"]["plots"][plot]["saved_owner"], 8);
        assert_eq!(pair["end"]["plots"][plot]["placed"], true);
    }
    let minor = envoy(&mut w, CityState::VaticanCity);
    let center = PlotId::new(2212);
    let settler = spawn_unit(r, &mut w, minor, i.settler, center, None);
    let destination =
        crate::lifecycle::apply_found_city(r, i, &mut w, minor, settler, center, String::new());
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        destination,
        ProductionItem::District {
            kind: i.holy_site,
            plot: PlotId::new(2296),
        },
    );
    // Supply final Desert assignments. The save does not date transfers.
    for (n, p) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if p["t"] == "TERRAIN_DESERT"
            && let Some(index) = pair["cities"]
                .as_array()
                .unwrap()
                .iter()
                .take(3)
                .position(|c| c["id"] == p["oc"])
        {
            let plot = PlotId::new(n as u32);
            if w.state()
                .board()
                .geometry()
                .distance(PlotId::new(2888), plot)
                <= 3
                && w.state().board().city_owner(plot) != Some(cities[index])
            {
                crate::climate::coast::claim(r, &mut w, cities[index], plot);
            }
        }
    }
    let campus = ProductionItem::District {
        kind: i.campus,
        plot: PlotId::new(2804),
    };
    order(&mut w, origin, campus);
    economy::queue::retain_orders(&mut w, origin, |_| false);
    let path = [
        2888, 2887, 2886, 2885, 2884, 2799, 2716, 2632, 2549, 2465, 2381, 2296, 2212,
    ]
    .map(PlotId::new);
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in path {
            s.discovered.insert(p.index());
        }
    });
    // Use the archived edge. Other explored plots and prior roads are unknown.
    w.remember_itinerary(origin, destination, path.to_vec());
    let mut previous = 0;
    for turn in 69..=90 {
        w.set_turn(turn);
        check_sample(history, w.state(), origin, turn);
        let science =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), origin)
                .income
                .science;
        if (86..=88).contains(&turn) {
            let recorded = |t: usize| {
                (pair["graphs"]["SCIENCEPERTURN"][t - 1][1].as_f64().unwrap() * 256.) as i64
            };
            let change = science - previous;
            assert_eq!(change, [332, -71, 0][turn as usize - 86]);
            let empire = recorded(turn as usize) - recorded(turn as usize - 1);
            assert_eq!(empire - change, [1, 256, 0][turn as usize - 86]);
        }
        previous = science;
        if turn == 90 {
            break;
        }
        if turn == 88 {
            // End the grants before production, then buy the Library.
            order(&mut w, origin, ProductionItem::Building(i.granary));
        }

        if turn == 89 {
            economy::queue::retain_orders(&mut w, origin, |_| false);
        }
        if turn == 84 {
            assert_eq!(
                pair["graphs"]["TOTALDISTRICTSBUILT"][8],
                serde_json::json!([84, 1.0])
            );
            order(&mut w, origin, campus);
            w.edit_city(origin, |c| c.queue[0].progress = c.queue[0].cost - 400);
        }
        let rt = SimRuntime::rebuild(w.state());
        let completed = economy::settle_city_activation(r, &mut w, &rt, origin);
        assert_eq!(completed, (turn == 84).then_some(campus), "T{turn}");
        if turn > 80 {
            trade::settle_routes(r, &mut w, ACTOR);
        }
        match turn {
            70 => recorded_policy(&mut w, "charismatic_leader", Some("diplomatic_league")),
            79 => merchants::activate(&pair, &mut w, "zhang_qian", 60),
            80 => {
                let c = w.state().cities().get(origin).unwrap();
                let flats = c
                    .territory
                    .iter()
                    .filter(|&&p| {
                        w.state().board().terrain(p) == Terrain::Desert
                            && !w.state().board().is_hills(p)
                            && w.state().board().geometry().distance(c.plot, p) <= 3
                    })
                    .collect::<Vec<_>>();
                assert_eq!(flats.len(), 8, "{flats:?}");
                let trader = spawn_unit(r, &mut w, ACTOR, i.trader, path[0], None);
                let route = trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap();
                assert_eq!(route.path, path);
                trade::apply_establish_route(r, i, &mut w, route);
                assert_eq!(
                    trade::city_trade_route_yields(r, w.state(), origin),
                    Yields::whole(0, 0, 11, 0, 0, 1)
                );
            }
            81 => {
                assert_eq!(
                    pair["graphs"]["GOVERNORTITLES"][4],
                    serde_json::json!([81, 1.0])
                );
                w.promote_governor(ACTOR, c6_rules::GovernorPromotion::Researcher);
            }
            82 => {
                assert_eq!(pair["start"]["plots"][3945]["r"], "RESOURCE_WINE");
                import(&mut w, PlotId::new(3945));
            }
            84 => {
                let city = w.state().cities().get(origin).unwrap();
                assert_eq!((city.production_overflow, city.overflow_fraction), (150, 0));
                let item = ProductionItem::Project(
                    r.projects
                        .iter()
                        .find(|p| p.key == "campus_research_grants")
                        .unwrap()
                        .kind,
                );
                economy::can_produce(r, w.state(), origin, item).unwrap();
                let cost = economy::city_production_cost_hundredths(r, w.state(), city, item);
                economy::queue::place_order(
                    r,
                    &mut w,
                    origin,
                    c6_state::ProductionOrder {
                        item,
                        cost,
                        progress: 0,
                        fraction: 0,
                    },
                    false,
                );
            }
            85 => cahokia(&pair, &mut w, origin),
            88 => {
                let item = ProductionItem::Building(i.library);
                assert_eq!(
                    economy::gold_purchase_cost_hundredths(r, w.state(), origin, item),
                    Some(28500)
                );
                let rt = SimRuntime::rebuild(w.state());
                economy::purchase(r, &mut w, &rt, origin, item);
            }
            89 => merchants::changes(&pair, &mut w, origin, turn),
            _ => {}
        }
    }
    (pair, state, origin)
}

fn check_sample(history: &Value, state: &GameState, origin: CityId, turn: u32) {
    let (r, _) = stock_rules();
    let key = turn.to_string();
    let c = state.cities().get(origin).unwrap();
    assert_eq!(history["Population"][&key], c.population);
    assert_eq!(history["DistrictsConstructed"][&key], c.districts.len());
    assert_eq!(
        history["BuildingsConstructed"][&key],
        c.buildings.iter_ones().count()
    );
    let values = economy::city_output_whole(r, state, origin);
    for (k, v) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
        .into_iter()
        .zip(values)
    {
        assert_eq!(history[k][&key], v, "T{turn} {k} {values:?}");
    }
}

#[test]
fn gotm_226_trader_checks_endpoint_revelation_before_cached_itinerary() {
    let (r, i) = stock_rules();
    let (mut state, origin) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let path = [55, 54, 53, 52, 51].map(PlotId::new);
    let settler = spawn_unit(r, &mut w, ACTOR, i.settler, path[4], None);
    let destination =
        crate::lifecycle::apply_found_city(r, i, &mut w, ACTOR, settler, path[4], String::new());
    w.remember_itinerary(origin, destination, path.to_vec());
    w.player_mut(ACTOR).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ACTOR, i.trader, path[0], None);
    w.update_player_sight(ACTOR, |s, _, _| {
        s.discovered.insert(path[0].index());
        s.discovered.remove(path[4].index());
    });
    assert_eq!(
        trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap_err(),
        "city is undiscovered"
    );
    assert!(trade::legal_destinations(r, w.state(), ACTOR, trader).is_empty());
    w.update_player_sight(ACTOR, |s, _, _| {
        // The planning API reuses only corridors visible in full.
        for plot in path {
            s.discovered.insert(plot.index());
            s.visible.insert(plot.index());
        }
    });
    assert_eq!(
        trade::legal_destinations(r, w.state(), ACTOR, trader),
        [destination]
    );
    assert_eq!(
        trade::prepare_route(r, w.state(), ACTOR, trader, destination)
            .unwrap()
            .path,
        path
    );
    assert!(trade::observed_path(r, w.state(), origin, destination, &[]));
    assert!(trade::offer(r, w.state(), origin, destination, &[]).is_some());
    w.update_player_sight(ACTOR, |s, _, _| {
        s.discovered.remove(path[0].index());
        s.visible.remove(path[0].index());
    });
    // A physical search can leave the root without a survey. An offer
    // or a dispatch must still reject the origin.
    assert!(trade::movement_connected(r, w.state(), origin, destination));
    assert!(!trade::observed_path(
        r,
        w.state(),
        origin,
        destination,
        &[]
    ));
    assert!(trade::offer(r, w.state(), origin, destination, &[]).is_none());
    assert_eq!(
        trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap_err(),
        "city is undiscovered"
    );
}

// The last of three starts was T149. Test whether an earlier dispatch
// can account for the T86 increase, with no pre-existing trading post.
fn cahokia(pair: &Value, w: &mut WorldMut<'_>, origin: CityId) {
    let (r, i) = stock_rules();
    let completions = pair["ownership"]["TOTALDISTRICTSBUILT"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["seat"] == 11)
        .collect::<Vec<_>>();
    assert_eq!(
        completions,
        [&serde_json::json!({"seat":11,"turn":80,"count":1})]
    );
    for n in [2900, 2984] {
        assert_eq!(pair["end"]["plots"][n]["saved_owner"], 11);
        assert_eq!(pair["end"]["plots"][n]["placed"], true);
    }
    // Reuse the Trade envoy supplied for the earlier Market control.
    let minor = w
        .state()
        .players()
        .iter()
        .find(|(_, p)| p.city_state == Some(CityState::Cahokia))
        .unwrap()
        .0;

    let center = PlotId::new(2900);
    let settler = spawn_unit(r, w, minor, i.settler, center, None);
    let dest = crate::lifecycle::apply_found_city(r, i, w, minor, settler, center, String::new());
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        w,
        &rt,
        dest,
        ProductionItem::District {
            kind: i.commercial_hub,
            plot: PlotId::new(2984),
        },
    );
    let path = [
        2888, 2889, 2890, 2974, 2975, 2976, 2977, 2978, 2979, 2980, 2981, 2982, 2899, 2900,
    ]
    .map(PlotId::new);
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in path {
            s.discovered.insert(p.index());
        }
    });
    let trader = spawn_unit(r, w, ACTOR, i.trader, path[0], None);
    let route = trade::prepare_route(r, w.state(), ACTOR, trader, dest).unwrap();
    assert_eq!(route.path, path);
    trade::apply_establish_route(r, i, w, route);
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), origin),
        Yields::whole(0, 0, 25, 0, 0, 1)
    );
}

#[test]
fn gotm_226_fresh_trade_path_requires_survey_even_on_owned_land() {
    let (r, i) = stock_rules();
    let (mut state, origin) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let path = [55, 54, 53, 52, 51].map(PlotId::new);
    let settler = spawn_unit(r, &mut w, ACTOR, i.settler, path[4], None);
    let dest =
        crate::lifecycle::apply_found_city(r, i, &mut w, ACTOR, settler, path[4], String::new());
    w.claim_plot_for_city(origin, path[2]);
    w.player_mut(ACTOR).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ACTOR, i.trader, path[0], None);
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in path {
            s.discovered.insert(p.index());
        }
        s.discovered.remove(path[2].index());
    });
    assert!(!trade::movement_connected(r, w.state(), origin, dest));
    assert!(trade::legal_destinations(r, w.state(), ACTOR, trader).is_empty());
    w.update_player_sight(ACTOR, |s, _, _| {
        s.discovered.insert(path[2].index());
    });
    assert_eq!(
        trade::prepare_route(r, w.state(), ACTOR, trader, dest)
            .unwrap()
            .path,
        path
    );
}
mod records;
