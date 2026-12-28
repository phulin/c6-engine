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
    }
    // Improvements and pillage contribute even across a foreign border.
    for (i, t) in ps.iter().enumerate() {
        if let Some(key) = t["im"].as_str() {
            let q = PlotId::new(i as _);
            if !w
                .state()
                .board()
                .geometry()
                .neighborhood(q, 1)
                .any(|n| ps[n.index()]["o"] == 0)
            {
                continue;
            }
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
    // FeatureAdded in the v6 plot flags. One additional planted tile
    // (2748) has since been cleared for an Aerodrome.
    for i in [
        2489, 2491, 2492, 2573, 2575, 2652, 2738, 2743, 2748, 2749, 2823, 2987, 2988, 2990, 3068,
        3074, 3237, 3319, 3320, 3411, 3488, 3495, 3496, 3581, 3587, 3658, 3667, 3752, 3830, 3908,
        3918, 3923, 3926, 3927, 3992, 4000, 4010, 4085, 4094, 4174,
    ] {
        let plot = PlotId::new(i);
        let feature = w.state().board().feature(plot);
        assert_eq!(
            feature,
            if i == 2748 {
                Feature::None
            } else {
                Feature::Woods
            }
        );
        w.plant_forest(plot);
        if feature == Feature::None {
            w.set_feature(plot, feature);
        }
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
        use GovernorPromotion::*;
        let (governor, promotions): (_, &[GovernorPromotion]) = match num(&c["id"]) {
            327684 => (GovernorKind::Magnus, &[]),
            65536 => (
                GovernorKind::Pingala,
                &[Connoisseur, Researcher, Grants, Curator],
            ),
            720906 => (
                GovernorKind::Liang,
                &[ZoningCommissioner, ReinforcedMaterials, ParksAndRecreation],
            ),
            851980 => (
                GovernorKind::Reyna,
                &[
                    Harbormaster,
                    ForestryManagement,
                    TaxCollector,
                    Contractor,
                    RenewableEnergy,
                ],
            ),
            _ => continue,
        };
        w.edit_governors(actor, |gov, posts| {
            posts[governor as usize] = city;
            gov.earned[governor as usize] = promotions.iter().fold(1, |mask, p| mask | p.bit());
            gov.sites
                .push((governor, city, governor.turns_to_establish()));
        });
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
    let mut counts = [0; 2];
    let mut differences = vec![];
    for (i, t) in ps.iter().enumerate().filter(|(_, t)| t["o"] == 0) {
        let q = PlotId::new(i as _);
        counts[usize::from(t["w"] == true)] += 1;
        let actual = parks::appeal(r, &state, q);
        if actual != expected(q) {
            differences.push((i, actual, expected(q)));
        }
    }
    assert_eq!(counts, [381, 22]);
    assert!(
        differences.is_empty(),
        "(plot, actual, saved) {differences:?}"
    );
    let mut total = 0;
    for park in state.parks() {
        let value = parks::tourism(r, &state, park, parks::appeal);
        assert_eq!(value, park.plots.into_iter().map(expected).sum::<i32>());
        total += value;
    }
    assert_eq!(total, 248);
}
