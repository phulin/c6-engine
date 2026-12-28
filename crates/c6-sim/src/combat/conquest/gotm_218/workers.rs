//! Check the income window between conquest and full citizen reassignment.
use super::*;
use c6_rules::Feature;
use c6_state::WorldMut;

#[test]
fn gotm_218_capture_keeps_placement_jobs_until_city_activation() {
    capture(2214, false);
    capture(2880, false);
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_last_captures_opening_food_and_gold() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let plots = &pair["end"]["plots"];
    assert_eq!(plots[2213]["f"], "FEATURE_REEF");
    for (i, res, improvement) in [
        (2216, "RESOURCE_CRABS", "IMPROVEMENT_FISHING_BOATS"),
        (2297, "RESOURCE_FISH", "IMPROVEMENT_FISHING_BOATS"),
        (2882, "RESOURCE_MAIZE", "IMPROVEMENT_FARM"),
    ] {
        assert_eq!(plots[i]["r"], res);
        assert_eq!(plots[i]["im"], improvement);
        assert_eq!(plots[i]["p"], false);
    }
    assert_eq!(plots[2877]["r"], "RESOURCE_OIL");
    assert_eq!(plots[3048]["wonder_type"], "BUILDING_PYRAMIDS");
    for plot in [2214, 2880] {
        let history = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["plot"] == plot && c["owner"] == 0)
            .unwrap();
        let (population, food, production, gold, faith) = capture(plot, false);
        for (name, n) in [
            ("Population", population),
            ("Food", food),
            ("Production", production),
            ("Gold", gold),
            ("Faith", faith),
        ] {
            assert_eq!(history[name]["147"], n, "{name} at {plot}");
        }
    }
}

#[test]
fn gotm_218_hanging_gardens_growth_after_capture() {
    capture(2214, true);
}

// Stand-in attacker and defenders. Use the surviving jobs, their XP2 upgrades
// and controlled amenities. Neither save records the individual attack orders.
fn capture(plot: u32, gardens: bool) -> (i32, i32, i32, i32, i32) {
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [a, b] = [PlayerId::new(0), PlayerId::new(1)];
    let p = PlotId::new;
    let resource = |key| r.resources.iter().find(|k| k.key == key).unwrap().kind;
    let found = |w: &mut WorldMut<'_>, owner, center| {
        lifecycle::apply_found_city(r, ids, w, owner, UnitId::NONE, p(center), String::new())
    };
    found(&mut w, a, 3733);
    found(&mut w, b, 2482);
    if gardens {
        let host = found(&mut w, a, 2317);
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "hanging_gardens")
            .unwrap()
            .kind;
        w.complete_wonder(kind, host, p(2401));
    }
    let sea = plot == 2214;
    let ring = w
        .state()
        .board()
        .geometry()
        .neighborhood(p(plot), 1)
        .collect::<Vec<_>>();
    for site in ring {
        let terrain = match site.index() {
            2298 | 2215 | 2129 | 2213 | 2297 | 2881 | 2796 => Terrain::Coast,
            2214 | 2130 => Terrain::Grassland,
            _ => Terrain::Desert,
        };
        w.set_terrain(site, terrain, false);
    }
    let city = found(&mut w, b, plot);
    w.set_turn(146);
    w.edit_city(city, |c| {
        c.population = if sea { 3 } else { 4 };
        c.food_stored = 800;
        c.locked_plots.push(p(plot + 1));
    });
    if sea {
        w.set_feature(p(2213), Feature::Reef);
        w.set_feature(p(2130), Feature::Woods);
        w.claim_plot_for_city(city, p(2216));
        w.set_terrain(p(2216), Terrain::Coast, false);
        w.set_resource(p(2216), resource("crabs"));
        w.set_resource(p(2297), ids.fish);
        for i in [2216, 2297] {
            w.set_improvement(p(i), ids.fishing_boats);
        }
        let mut player = w.player_mut(a).unwrap();
        player.complete_tech(ids.cartography);
        player.complete_civic(
            r.civics
                .iter()
                .find(|c| c.key == "colonialism")
                .unwrap()
                .kind,
        );
        w.add_city_building(city, ids.ancient_walls);
    } else {
        for i in [2882, 2877, 3048] {
            w.claim_plot_for_city(city, p(i));
        }
        w.set_terrain(p(2882), Terrain::Plains, false);
        w.set_terrain(p(2877), Terrain::Desert, false);
        w.set_terrain(p(3048), Terrain::Desert, false);
        w.set_resource(p(2882), resource("maize"));
        w.set_improvement(p(2882), ids.farm);
        w.set_resource(p(2877), ids.oil);
        w.player_mut(a)
            .unwrap()
            .complete_tech(r.resource(ids.oil).reveal_tech.unwrap());
        w.add_city_building(city, ids.monument);
        w.complete_wonder(ids.pyramids, city, p(3048));
    }
    let (kind, site) = if sea {
        (ids.theater_square, p(2130))
    } else {
        (ids.harbor, p(2796))
    };
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        c6_state::ProductionItem::District { kind, plot: site },
    );
    if !sea {
        let district = w.state().board().district(site).unwrap();
        w.damage_district(r, district);
    }
    w.set_war(a, b, true);
    let attacker = world::spawn_unit(r, &mut w, a, ids.galley, p(plot + 1), None);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        super::super::take_city(r, &mut w, &rt, attacker, city),
        Some(city)
    );
    w.edit_city(city, |c| c.luxury_amenities = u8::from(sea).into());
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.food_stored, 0);
    assert!(c.locked_plots.is_empty());
    let mut jobs = c.worked_plots.clone();
    jobs.sort_unstable();
    if sea {
        assert_eq!(jobs, [p(2213), p(2297)]);
    } else {
        assert_eq!(jobs, [p(2877), p(2881), p(2882)]);
    }
    let y = economy::city_yields(r, w.state(), city);
    let opening = (
        i32::from(c.population),
        y.food / 100,
        y.production / 100,
        y.gold / 100,
        y.faith / 100,
    );
    assert_eq!(
        opening,
        if sea {
            (2, 7, 1, 2, 1)
        } else {
            (3, 5, 2, 1, 0)
        }
    );
    w.set_turn(147);
    let rt = SimRuntime::rebuild(w.state());
    economy::settlement::settle_city_activation(r, &mut w, &rt, city);
    let c = w.state().cities().get(city).unwrap();
    let mut jobs = c.worked_plots.clone();
    jobs.sort_unstable();
    let y = economy::city_yields(r, w.state(), city);
    assert_eq!(c.population, 2);
    if sea {
        if gardens {
            // A 15% bonus adds 38 ticks to 256. At loyalty 50 the city
            // retains 73 per surplus Food. The stored bar uses 6400 units.
            assert_eq!(i32::from(c.food_fraction) + 64 * c.food_stored, 219 * 25);
        }
        assert_eq!(jobs, [p(2216), p(2297)]);
        assert_eq!((y.food, y.production, y.gold), (700, 150, 400));
    } else {
        assert_eq!(jobs, [p(2877), p(2882)]);
        assert_eq!((y.food, c.food_stored, c.food_fraction), (400, 2300, 0));
    }
    opening
}
