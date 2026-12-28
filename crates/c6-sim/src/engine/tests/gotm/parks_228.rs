//! Final-map controls, not a reconstruction of the lost construction orders.
use super::*;
use crate::{CultureOrder, progression::parks, world::spawn_unit};
use c6_rules::{GovernorKind, GovernorPromotion};
use c6_state::works::Park;

#[test]
#[ignore = "requires the prepared Game of the Month 228 save pair"]
fn gotm_228_mountain_appeal_and_park_selection() {
    let path = std::env::var("C6_GOTM_228").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    assert_eq!(d["seat"]["leader"], "LEADER_T_ROOSEVELT");
    assert_eq!(d["end"]["turn"], 203);
    let mut state = load_map(&d, "end", Leader::BullMoose);
    let actor = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(203);
    w.player_mut(actor)
        .unwrap()
        .insert_civic(r.forest_planting.unwrap());
    let mut cities = vec![];
    for c in d["cities"].as_array().unwrap() {
        let city = crate::lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            "Test".into(),
        );
        cities.push((c, city));
    }
    let ps = d["end"]["plots"].as_array().unwrap();
    let mut mountains = vec![];
    for (i, t) in ps.iter().enumerate().filter(|(_, t)| t["o"] == 0) {
        let q = PlotId::new(i as _);
        let city = cities.iter().find(|(c, _)| c["id"] == t["oc"]).unwrap().1;
        w.transfer_territory(city, q);
        if w.state().board().terrain(q) == Terrain::Mountain {
            mountains.push(q);
        }
        if let Some(key) = t["im"].as_str() {
            let key = key.trim_start_matches("IMPROVEMENT_").to_ascii_lowercase();
            let k = r
                .improvements
                .iter()
                .find(|k| k.key == key)
                .unwrap_or_else(|| panic!("{key}"));
            w.set_improvement(q, k.kind);
            if t["p"] == true {
                w.set_improvement_pillaged(q, true);
            }
        }
    }
    // FeatureAdded bit on the park tiles and their competing sites.
    for i in [3411, 3495, 3658] {
        let plot = PlotId::new(i);
        assert_eq!(w.state().board().feature(plot), Feature::Woods);
        w.plant_forest(plot);
    }
    for (c, city) in cities {
        let center = w.state().cities().get(city).unwrap().districts[0];
        for t in c["districts"].as_array().unwrap() {
            let mut district = *w.state().districts().get(center).unwrap();
            let key = t["type"]
                .as_str()
                .unwrap()
                .trim_start_matches("DISTRICT_")
                .to_ascii_lowercase();
            let key = if key == "theater" {
                "theater_square"
            } else {
                &key
            };
            district.kind = r
                .districts
                .iter()
                .find(|k| k.key == key)
                .unwrap_or_else(|| panic!("{key}"))
                .kind;
            district.plot = PlotId::new(num(&t["plot"]));
            district.completed = t["complete"].as_bool().unwrap();
            w.insert_district(district);
        }
        for t in c["wonders"].as_array().unwrap() {
            let key = t["type"]
                .as_str()
                .unwrap()
                .trim_start_matches("BUILDING_")
                .to_ascii_lowercase();
            let kind = r
                .wonders
                .iter()
                .find(|k| k.key == key)
                .unwrap_or_else(|| panic!("{key}"))
                .kind;
            w.complete_wonder(kind, city, PlotId::new(num(&t["plot"])));
        }
        if c["id"] == 851980 {
            let governor = GovernorKind::Reyna;
            w.edit_governors(actor, |gov, posts| {
                posts[governor as usize] = city;
                gov.earned[governor as usize] = 1 | GovernorPromotion::ForestryManagement.bit();
                gov.sites
                    .push((governor, city, governor.turns_to_establish()));
            });
        }
    }
    let north = |base: u32| PlotId::new(base + 2 * num(&d["end"]["width"]));
    // At the finish the first park already exists. In its absence the
    // higher-Appeal site with base 3000 would now take precedence.
    let mut control = state.clone();
    let mut w = control.world_mut(&mut log);
    let unit = spawn_unit(r, &mut w, actor, ids.naturalist, PlotId::new(2917), None);
    assert!(parks::prepare(r, w.state(), actor, unit, north(2917)).is_none());
    w.move_unit(unit, PlotId::new(3084));
    assert!(parks::prepare(r, w.state(), actor, unit, north(3000)).is_some());
    let plots = parks::site(&state, north(2917)).unwrap();
    let city = state.board().city_owner(plots[3]).unwrap();
    state.world_mut(&mut log).create_park(Park {
        founder: actor,
        city,
        plots,
    });
    for base in [3163, 3658, 2997, 3334, 3327, 3751, 3822, 3669] {
        let north = north(base);
        let tile = parks::site(&state, north)
            .unwrap()
            .into_iter()
            .find(|&q| state.board().is_passable_land(q))
            .unwrap();
        let naturalist = spawn_unit(
            r,
            &mut state.world_mut(&mut log),
            actor,
            ids.naturalist,
            tile,
            None,
        );
        let mut sim =
            Simulator::from_parts(Arc::clone(r), ids, state).with_runtime_verification(true);
        sim.execute(
            actor,
            Command::Culture(CultureOrder::CreatePark { naturalist, north }),
        )
        .unwrap_or_else(|e| panic!("base {base}: {e:?}"));
        state = sim.state;
        assert!(state.units().get(naturalist).is_none());
    }
    let expected = |q: PlotId| ps[q.index()]["saved_appeal"].as_i64().unwrap() as i32;
    assert_eq!(mountains.len(), 68);
    assert_eq!(mountains.iter().filter(|&&q| expected(q) == 7).count(), 39);
    assert_eq!(state.parks().len(), 9);
    for q in mountains
        .into_iter()
        .chain(state.parks().iter().flat_map(|park| park.plots))
    {
        assert_eq!(parks::appeal(r, &state, q), expected(q), "plot {q:?}");
    }
    let mut total = 0;
    for park in state.parks() {
        let value = parks::tourism(r, &state, park, parks::appeal);
        assert_eq!(value, park.plots.into_iter().map(expected).sum::<i32>());
        total += value;
    }
    assert_eq!(total, 248);
}
