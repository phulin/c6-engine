use super::*;
use c6_core::StockRng;

#[test]
fn xp2_resume_counts_protected_and_repeated_events_without_double_counting() {
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let bank = PlotId::new(40);
    let cone = PlotId::new(31);
    w.set_floodplain(bank, 12, 0);
    w.set_feature(cone, Feature::Volcano);
    w.edit_climate(|c| {
        let d = &mut c.disasters;
        d.volcanoes[0].eruptions = [0, 1, 0];
        for turn in [4, 9] {
            let mut e = Occurrence::new(turn, Source::River, Severity::Extreme, bank);
            e.river = Some(12);
            e.mitigated = turn == 4;
            d.history.push(e);
        }
        d.history
            .push(Occurrence::new(6, Source::Volcano, Severity::Major, cone));
    });
    for _ in 0..2 {
        w.resume_xp2_climate();
        let d = &w.state().climate().disasters;
        assert_eq!(d.rivers[0].floods, [0, 0, 2]);
        assert_eq!(d.volcanoes[0].eruptions, [0, 1, 0]);
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with site histories"]
fn gotm_228_senegal_and_volcano_weights() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    // A single test farm exercises the damage count. The final map cannot
    // identify the missing improvement or the earlier population.
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(2194),
        String::new(),
    );
    let farm = PlotId::new(1704);
    w.claim_plot_for_city(city, farm);
    w.set_improvement(farm, ids.farm);
    let c = &d["climate"];
    let sites = c["sites"].as_array().unwrap();
    let history = c["events"].as_array().unwrap();
    let (last, prior) = history.split_last().unwrap();
    for site in &sites[..6] {
        let id = num(&site["river"]);
        for p in c["banks"][num(&site["plot"]).to_string()]
            .as_array()
            .unwrap()
        {
            w.set_floodplain(PlotId::new(num(p)), id, u8::MAX);
        }
    }
    w.edit_climate(|c| {
        let ds = &mut c.disasters;
        for river in &mut ds.rivers {
            river.named = true;
        }
        for event in prior.iter().filter(|e| e["protected"].is_boolean()) {
            let site = sites.iter().find(|s| s["plot"] == event["plot"]).unwrap();
            let river = site["river"].as_u64().map(|id| id as u32);
            let source = if river.is_some() {
                Source::River
            } else {
                Source::Volcano
            };
            let severity = [Severity::Minor, Severity::Major, Severity::Extreme]
                [num(&event["severity"]) as usize];
            let mut e = Occurrence::new(
                num(&event["turn"]),
                source,
                severity,
                PlotId::new(num(&event["plot"])),
            );
            e.river = river;
            e.mitigated = event["protected"] == true;
            ds.history.push(e);
        }
        assert_eq!(ds.history.len(), 77);
        assert_eq!(
            ds.history
                .iter()
                .filter(|e| e.mitigated)
                .map(|e| e.turn)
                .collect::<Vec<_>>(),
            [156, 190]
        );
    });
    let registry: Vec<_> = sites[6..]
        .iter()
        .map(|v| {
            (
                PlotId::new(num(&v["plot"])),
                v["named"] == true,
                v["active"].as_i64().unwrap() as i32,
            )
        })
        .collect();
    w.restore_xp2_volcanoes(&registry).unwrap();
    w.set_turn(203);
    sample(&d, &mut w);
    let spread = prior.last().unwrap();
    assert_eq!(spread["kind"], "JUNGLE_FIRE");
    assert_eq!(spread["turn"], 203);
    assert_eq!(spread["spread"], true);
    let fire = PlotId::new(num(&spread["plot"]));
    w.edit_climate(|c| {
        let mut e = Occurrence::new(203, Source::RainforestFire, Severity::Major, fire);
        e.spread = true;
        e.end_turn = num(&spread["end"]);
        e.population_lost = num(&spread["pop"]);
        e.fertility_added = num(&spread["gains"]) as i32;
        c.disasters.history.push(e);
    });
    // Counterfactual draws on the same pre-flood state. Deactivate the
    // first active cone, then ticket 357 selects the new first active cone.
    let mut alternative = w.state().clone();
    let mut changes = DeltaLog::new();
    let mut alt = alternative.world_mut(&mut changes);
    *alt.gameplay_rng() = StockRng::from_seed(479);
    crate::disasters::advance(r, &mut alt, false, &mut vec![]);
    let ds = &alt.state().climate().disasters;
    assert_eq!(ds.volcanoes[0].plot, PlotId::new(4285));
    assert_eq!(ds.volcanoes[0].active_since, None);
    let drawn = ds.history.last().unwrap();
    assert_eq!(
        (drawn.plot, drawn.severity),
        (PlotId::new(2445), Severity::Minor)
    );
    // Synthetic draws after the recorded fire spread. The first leaves
    // activity unchanged, then the shared event pool selects the Senegal.
    *w.gameplay_rng() = StockRng::from_seed(59134);
    crate::disasters::advance(r, &mut w, false, &mut vec![]);
    let climate = w.state().climate();
    let odds = &climate.hazard_chances;
    let values = [
        odds.storm,
        odds.drought,
        odds.flood,
        odds.eruption,
        odds.storm_from_warming,
        odds.drought_from_warming,
        odds.flood_from_warming,
        0,
        odds.fire,
        odds.one_off,
        odds.fire_from_warming,
        0,
    ];
    assert_eq!(
        values.map(|x| u32::from(x) * 256),
        c["odds"]
            .as_array()
            .unwrap()
            .iter()
            .map(num)
            .collect::<Vec<_>>()
            .as_slice()
    );
    let ds = &climate.disasters;
    let e = ds.history.last().unwrap();
    assert_eq!(w.state().current_random_event(), Some(e));
    assert!(w.state().current_random_event_at(fire).unwrap().spread);
    assert_eq!(crate::current_affected_cities(w.state()), [city]);
    assert_eq!(e.source, Source::River);
    assert_eq!(e.plot, farm);
    assert_eq!(e.tiles_damaged, last["tiles"]);
    assert_eq!(e.population_lost, last["pop"]);
    assert_eq!(e.units_lost, last["units"]);
    assert_eq!(e.fertility_added, last["gains"]);
    assert!(w.state().board().improvement(farm).is_none());
    assert_eq!(
        ds.fertility(PlotId::new(1621)),
        Yields::whole(0, 1, 0, 0, 0, 0)
    );
    for (site, counts) in sites.iter().zip(
        ds.rivers
            .iter()
            .map(|r| r.floods)
            .chain(ds.volcanoes.iter().map(|v| v.eruptions)),
    ) {
        assert_eq!(serde_json::json!(counts), site["counts"]);
    }
}

#[test]
fn xp2_cones_reject_incomplete_registry_and_expire_independently_of_activity() {
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [a, b] = [31, 49].map(PlotId::new);
    for p in [a, b] {
        w.set_feature(p, Feature::Volcano);
    }
    let rows = [(b, true, 0), (a, true, 3)];
    assert!(w.restore_xp2_volcanoes(&rows[..1]).is_err());
    assert!(w.restore_xp2_volcanoes(&[rows[0]; 2]).is_err());
    assert_eq!(w.state().climate().disasters.volcanoes[0].plot, a);
    w.restore_xp2_volcanoes(&rows).unwrap();
    assert_eq!(w.state().volcano_at(b).unwrap().active_since, None);
    w.edit_climate(|c| {
        for (turn, severity) in [(5, Severity::Extreme), (6, Severity::Minor)] {
            c.disasters
                .history
                .push(Occurrence::new(turn, Source::Volcano, severity, b));
        }
    });
    w.set_turn(6);
    assert_eq!(w.state().eruption_at(b), Some((Severity::Minor, 1)));
    w.set_turn(7);
    assert_eq!(w.state().eruption_at(b), None);
}

#[test]
#[ignore = "requires both 228 feature manager vectors"]
fn gotm_228_unzen_eruption_duration_and_soil() {
    use c6_rules::disasters::EVENTS;
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, _) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let c = &d["climate"];
    let rows: Vec<_> = c["opening_cones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (PlotId::new(num(p)), false, -1))
        .collect();
    assert_eq!(rows.len(), 28);
    w.restore_xp2_volcanoes(&rows).unwrap();
    let sites = &c["sites"].as_array().unwrap()[6..];
    let cone = PlotId::new(1214);
    let index = rows.iter().position(|v| v.0 == cone).unwrap();
    assert_eq!(sites[index]["active"], 21);
    // Isolate each recorded discovery, without assigning turns or unit paths.
    let before = w.state().rng().gameplay.call_count();
    for (row, site) in rows.iter().zip(sites) {
        if num(&site["discoverer"]) != 0 {
            w.discover_hazards(row.0);
            w.discover_hazards(row.0);
        }
        assert_eq!(w.state().volcano_at(row.0).unwrap().named, site["named"]);
    }
    assert_eq!(w.state().rng().gameplay.call_count() - before, 26);
    w.edit_climate(|c| c.disasters.volcanoes[index].active_since = Some(21));
    for (i, key) in [(1215, "wheat"), (1297, "rice"), (1130, "coal")] {
        assert_eq!(
            d["start"]["plots"][i]["r"],
            format!("RESOURCE_{}", key.to_uppercase())
        );
        let k = r.resources.iter().find(|v| v.key == key).unwrap().kind;
        w.set_resource(PlotId::new(i as u32), k);
    }
    let ring = [1298, 1215, 1130, 1129, 1213, 1297];
    let events: Vec<_> = c["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["plot"] == 1214)
        .collect();
    assert_eq!(events.len(), 4);
    // One compatible sequence on empty plots. T61 losses are not modeled.
    for (row, seed) in events.into_iter().zip([62, 4, 33217, 509]) {
        let turn = num(&row["turn"]);
        let event = EVENTS
            .into_iter()
            .find(|e| {
                e.source == Source::Volcano && e.severity.index() as u32 == num(&row["severity"])
            })
            .unwrap();
        w.set_turn(turn);
        *w.gameplay_rng() = StockRng::from_seed(seed);
        let result = crate::disasters::apply_at(r, &mut w, event, index);
        assert_eq!(result.fertility_added, row["gains"]);
        assert_eq!(result.end_turn, row["end"]);
        let duration = num(&row["severity"]) + 1;
        for elapsed in 0..=duration {
            w.set_turn(turn + elapsed);
            for p in ring.map(PlotId::new).into_iter().chain([cone]) {
                assert_eq!(
                    w.state().eruption_at(p),
                    (elapsed < duration).then_some((event.severity, duration - elapsed))
                );
            }
        }
    }
    for (n, i) in ring.into_iter().enumerate() {
        let p = PlotId::new(i);
        let end = &d["end"]["plots"][i as usize];
        let b = w.state().board();
        assert_eq!(end["f"], "FEATURE_VOLCANIC_SOIL");
        assert_eq!(b.feature(p), Feature::VolcanicSoil);
        assert_eq!(b.resource(p).is_some(), end["r"].is_string());
        let ds = &w.state().climate().disasters;
        let extra = c["extra"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x[0] == i)
            .unwrap();
        let y = |j: usize| num(&extra[1][j]) as i32;
        assert_eq!(ds.fertility_index(p), Some(n));
        assert_eq!(
            ds.fertility(p),
            Yields::whole(y(0), y(1), y(2), y(3), y(4), y(5))
        );
    }
}

fn named_eruption(severity: Severity) -> c6_rules::disasters::Event {
    c6_rules::disasters::EVENTS
        .into_iter()
        .find(|e| e.source == Source::Volcano && e.severity == severity)
        .unwrap()
}

#[test]
fn gentle_eruption_pillages_each_farm_before_removing_the_next_deposit() {
    let (r, i) = stock_rules();
    let (mut state, _, city) = grassland_city();
    let mut setup = DeltaLog::new();
    let mut w = state.world_mut(&mut setup);
    w.set_feature(PlotId::new(31), Feature::Volcano);
    let farms = [41, 30].map(PlotId::new);
    for p in farms {
        assert_eq!(w.state().board().city_owner(p), Some(city));
        w.set_resource(p, i.wheat);
        w.set_improvement(p, i.farm);
    }
    let mut log = DeltaLog::new();
    crate::disasters::apply_at(
        r,
        &mut state.world_mut(&mut log),
        named_eruption(Severity::Minor),
        0,
    );
    for p in farms {
        assert!(state.board().resource(p).is_none());
        assert!(state.board().is_improvement_pillaged(p));
    }
    let edits: Vec<_> = log
        .entries()
        .iter()
        .filter_map(|e| match e {
            c6_state::Delta::PlotChanged { plot } if farms.contains(plot) => Some(*plot),
            _ => None,
        })
        .take(4)
        .collect();
    assert_eq!(edits, [farms[0], farms[0], farms[1], farms[1]]);
}

#[test]
fn extended_eruption_rolls_beyond_an_impassable_inner_ring() {
    let (r, i) = stock_rules();
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let cone = PlotId::new(20);
    w.set_feature(cone, Feature::Volcano);
    for q in w.state().board().geometry().neighbors_raw(cone) {
        w.set_terrain(q, Terrain::Mountain, false);
    }
    w.edit_climate(|c| c.disasters.intensity = c6_rules::disasters::Intensity::Heavy);
    let outer = PlotId::new(22);
    w.set_resource(outer, i.stone);
    let before = w.state().rng().gameplay.call_count();
    // Even the two zero-chance outer rows of a gentle eruption roll.
    crate::disasters::apply_at(r, &mut w, named_eruption(Severity::Minor), 0);
    assert_eq!(w.state().rng().gameplay.call_count() - before, 24);
    assert_eq!(w.state().board().resource(outer), Some(i.stone));
}

#[test]
#[ignore = "requires the prepared 228 pair with Cincinnati moments"]
fn gotm_228_mauna_loa_and_cincinnati() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let cone = PlotId::new(3498);
    let site = w
        .state()
        .climate()
        .disasters
        .volcanoes
        .iter()
        .position(|v| v.plot == cone)
        .unwrap();
    let events: Vec<_> = d["climate"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["plot"] == cone.index())
        .collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["kind"], "VOLCANO_CATASTROPHIC");
    assert_eq!(events[0]["turn"], 66);
    assert_eq!(events[1]["turn"], 193);
    w.set_turn(num(&events[0]["turn"]));
    let stones = [3414, 3497].map(PlotId::new);
    for p in stones {
        assert_eq!(d["start"]["plots"][p.index()]["r"], "RESOURCE_STONE");
        w.set_resource(p, i.stone);
    }
    // Isolate deterministic damage on the opening terrain. The save
    // cannot separate the individual fertility rolls of the two eruptions.
    crate::disasters::apply_at(r, &mut w, named_eruption(Severity::Major), site);
    for p in stones {
        assert!(w.state().board().resource(p).is_none());
        assert!(d["end"]["plots"][p.index()]["r"].is_null());
    }
    let c = &d["cincinnati"];
    let center = PlotId::new(num(&c["volcano"][1]));
    assert_eq!(w.state().board().geometry().distance(center, cone), 2);
    assert_eq!(c["golden"][0], c["volcano"][0]);
    assert_eq!(
        num(&d["turns"][87]["era"]) + num(&c["volcano"][2]),
        d["turns"][88]["era"]
    );
    assert_eq!(c["mine"][1], stones[0].index());
    assert_eq!(c["mine"][2], 1);
    let report = report(&d, &d["cities"][5]);
    assert_eq!(report["Food"]["89"], 5);
    assert_eq!(report["Production"]["89"], 3);
    assert_eq!(
        num(&report["Production"]["92"]) - num(&report["Production"]["91"]),
        2
    );
    assert_eq!(d["opening_sites"][17], serde_json::json!([90, 3330, 170]));
}

#[test]
fn minor_recon_earns_wonder_xp_once_without_taking_the_major_first() {
    use crate::progression::ages::exploration::Discoveries;
    let (r, i) = stock_rules();
    let (mut state, major, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        81,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let scout = crate::world::spawn_unit(r, &mut w, minor, i.scout, PlotId::new(1), None);
    for plot in [2, 3, 4, 5] {
        w.set_natural_wonder(
            PlotId::new(plot),
            NaturalWonderKind::new(if plot < 4 { 0 } else { 1 }),
        );
    }
    for (owner, index, visible, witness) in [
        (minor, 2, true, Some(scout)),
        (minor, 3, true, Some(scout)),
        (minor, 4, false, None),
        (minor, 5, true, Some(scout)),
        (major, 2, true, None),
    ] {
        let p = w.state().players().get(owner).unwrap();
        let mut seen = Discoveries::start(w.state(), owner).unwrap();
        seen.observe(
            |j| p.discovered.contains(j),
            w.state().board(),
            index,
            visible,
            witness,
        )
        .unwrap()
        .apply(r, &mut w, owner);
        assert_eq!(w.state().units().get(scout).unwrap().xp, 10);
    }
    assert_eq!(w.state().players().get(minor).unwrap().ages.era_score, 0);
    assert_eq!(w.state().players().get(major).unwrap().ages.era_score, 3);
}

#[test]
#[ignore = "requires the prepared 228 pair with Pantanal history"]
fn gotm_228_pantanal_and_baltimore() {
    use crate::progression::ages::exploration::Discoveries;
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, _) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for row in d["pantanal"].as_array().unwrap() {
        w.set_turn(num(&row[0]));
        let owner = PlayerId::new(num(&row[1]));
        // No witness or path assigned. Separate sight updates test the
        // feature latch across all four possible first-reveal tiles.
        for plot in [963, 964, 1047, 1048] {
            assert_eq!(d["start"]["plots"][plot]["f"], "FEATURE_PANTANAL");
            let p = w.state().players().get(owner).unwrap();
            let mut seen = Discoveries::start(w.state(), owner).unwrap();
            seen.visit(&p.discovered, w.state().board(), plot, true);
            seen.finish(r, &mut w, owner);
            assert_eq!(
                w.state().players().get(owner).unwrap().ages.era_score,
                row[2]
            );
        }
    }
    let merchant = &d["marco_polo"];
    assert_eq!(merchant[0], 91);
    assert_eq!(merchant[1], d["cities"][1]["plot"]);
    assert_eq!(
        num(&d["turns"][90]["era"])
            + num(&merchant[2])
            + num(&d["cincinnati"]["mine"][2])
            + num(&d["pantanal"][3][2]),
        d["turns"][91]["era"]
    );
    let prod = &report(&d, &d["cities"][1])["Production"];
    assert_eq!(num(&prod["94"]) - num(&prod["93"]), 3);
}

#[test]
#[ignore = "requires the prepared 228 pair with Cincinnati"]
fn gotm_228_cincinnati_marsh_growth_control() {
    use economy::actions::{BuilderAction, apply_builder_action, prepare_builder_action};
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let center = PlotId::new(num(&d["cities"][5]["plot"]));
    let site = PlotId::new(num(&d["opening_sites"][17][1]));
    w.set_turn(88);
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, A, UnitId::NONE, center, String::new());
    // Isolate a possible T89 removal before placement. Only the counts
    // enter price escalation. Irrigation supplies the removal technology.
    w.set_turn(89);
    let mut p = w.player_mut(A).unwrap();
    p.insert_tech(i.irrigation);
    for t in r
        .techs
        .iter()
        .filter(|t| t.kind != i.irrigation)
        .take(num(&d["turns"][88]["techs"]) as usize - 1)
    {
        p.insert_tech(t.kind);
    }
    for c in r
        .civics
        .iter()
        .take(num(&d["turns"][88]["civics"]) as usize)
    {
        p.insert_civic(c.kind);
    }
    assert_eq!(w.state().board().feature(site), Feature::Marsh);
    let builder = crate::world::spawn_unit(r, &mut w, A, i.builder, site, None);
    let rt = crate::SimRuntime::rebuild(w.state());
    let plan =
        prepare_builder_action(r, w.state(), A, builder, BuilderAction::RemoveFeature).unwrap();
    assert_eq!(plan.yields.food, 6300);
    let pop = &report(&d, &d["cities"][5])["Population"];
    assert_eq!(w.state().cities().get(city).unwrap().population, pop["89"]);
    apply_builder_action(r, &mut w, &rt, A, plan);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.population, pop["90"]);
    assert_eq!(c.food_stored, 2300);
    // The next food credit needs only one Food to cross the 24 threshold.
    assert!(economy::credit_food(&mut w, city, 100));
    assert_eq!(w.state().cities().get(city).unwrap().population, pop["91"]);
}

fn complete_site(
    w: &mut WorldMut<'_>,
    city: c6_core::CityId,
    plot: PlotId,
    role: c6_rules::DistrictRole,
) {
    let (r, _) = stock_rules();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == role && !d.unique)
        .unwrap()
        .kind;
    let rt = crate::SimRuntime::rebuild(w.state());
    economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
}

#[test]
fn minor_preserve_does_not_receive_the_major_culture_bomb() {
    let (r, i) = stock_rules();
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        81,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        minor,
        UnitId::NONE,
        PlotId::new(0),
        String::new(),
    );
    let site = PlotId::new(2);
    w.claim_plot_for_city(city, site);
    let vacant = PlotId::new(3);
    assert_eq!(w.state().board().owner(vacant), None);
    complete_site(&mut w, city, site, c6_rules::DistrictRole::Preserve);
    assert_eq!(w.state().board().owner(vacant), None);
    assert_eq!(crate::progression::parks::appeal(r, w.state(), vacant), 1);
}

#[test]
#[ignore = "requires the prepared 228 pair with both Preserve trigger counts"]
fn gotm_228_boston_preserve_and_cincinnati_hub() {
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    assert_eq!(
        d["preserve_triggers"],
        serde_json::json!({"start":8,"finish":8})
    );
    assert_eq!(d["opening_sites"][18], serde_json::json!([93, 2661, 180]));
    assert_eq!(d["opening_sites"][19], serde_json::json!([95, 3078, 180]));
    let found = |w: &mut WorldMut<'_>, n: usize| {
        let row = &d["cities"][n];
        w.set_turn(num(&row["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        )
    };
    let boston = found(&mut w, 3);
    let cincinnati = found(&mut w, 5);
    // Keep the outer ring vacant to isolate the scope of the trigger.
    // The final owners do not specify the order of past border changes.
    let site = PlotId::new(num(&d["opening_sites"][14][1]));
    w.claim_plot_for_city(boston, site);
    let mountain = PlotId::new(3167);
    assert_eq!(w.state().board().owner(mountain), None);
    complete_site(&mut w, boston, site, c6_rules::DistrictRole::Preserve);
    assert_eq!(w.state().board().city_owner(mountain), Some(boston));
    assert_eq!(d["end"]["plots"][3167]["oc"], d["cities"][3]["id"]);
    let hub = PlotId::new(num(&d["opening_sites"][17][1]));
    complete_site(
        &mut w,
        cincinnati,
        hub,
        c6_rules::DistrictRole::CommercialHub,
    );
    let id = w.state().board().district(hub).unwrap();
    assert_eq!(economy::district_output(r, w.state(), id).unwrap().gold, 0);
    let row = report(&d, &d["cities"][5]);
    for t in 90..=104 {
        assert_eq!(row["Gold"][t.to_string()], 0);
    }
    assert_eq!(row["Population"]["96"], 3);
    assert_eq!(row["Population"]["97"], 4);
    assert_eq!(row["Population"]["98"], 5);
    assert_eq!(d["opening_sites"][21], serde_json::json!([99, 3661, 185]));
    assert_eq!(d["opening_sites"][25], serde_json::json!([105, 3244, 204]));
    assert_eq!(d["start"]["plots"][3244]["f"], "FEATURE_MARSH");
    assert_eq!(d["turns"][104]["changes"]["DistrictsConstructed"], 2);
    let population = &report(&d, &d["cities"][6])["Population"];
    for (turn, count) in [("104", 1), ("105", 3), ("106", 4)] {
        assert_eq!(population[turn], count);
    }
}

#[test]
fn circumnavigation_cannot_use_fog_copied_after_the_last_visible_reveal() {
    use c6_state::MomentKey::Circumnavigated;
    let (r, i) = stock_rules();
    for fog in [8, 80] {
        let (mut state, donor, _) = grassland_city();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let viewer = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            81,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
        w.set_met(donor, viewer);
        w.update_player_sight(viewer, |p, _, _| {
            for x in 0..8 {
                p.discovered.insert(x);
            }
        });
        // The city gives live vision near the middle of the map. Only
        // a fog report at either end of map order covers column eight.
        w.update_player_sight(donor, |p, _, _| {
            p.discovered.insert(fog);
        });
        crate::visibility::grant_map(r, &mut w, donor, viewer);
        let awarded = |s: &GameState| s.history().contains(&(viewer, Circumnavigated));
        assert_eq!(awarded(w.state()), fog == 8);
        assert!(
            w.state()
                .players()
                .get(viewer)
                .unwrap()
                .discovered
                .contains(fog)
        );
        crate::visibility::grant_map(r, &mut w, donor, viewer);
        assert_eq!(awarded(w.state()), fog == 8);
        crate::world::spawn_unit(r, &mut w, donor, i.scout, PlotId::new(0), None);
        crate::visibility::grant_map(r, &mut w, donor, viewer);
        assert!(awarded(w.state()));
    }
}

#[test]
#[ignore = "requires the 228 circumnavigation and Everest moments"]
fn gotm_228_circumnavigation_and_everest() {
    use crate::progression::ages::exploration::Discoveries;
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, _) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let circle = &d["circumnavigation"];
    let trigger = num(&circle[1]) as usize;
    w.set_turn(num(&circle[0]));
    // The moment preserves the triggering plot, not earlier exploration.
    // Supply every other column under fog, without inventing a unit path.
    let width = num(&d["start"]["width"]) as usize;
    w.update_player_sight(A, |p, _, _| {
        for x in 0..width {
            if x != trigger % width {
                p.discovered.insert(x);
            }
        }
    });
    let mut seen = Discoveries::start(w.state(), A).unwrap();
    let known = &w.state().players().get(A).unwrap().discovered;
    seen.visit(known, w.state().board(), trigger, true);
    seen.finish(r, &mut w, A);
    assert_eq!(
        w.state().players().get(A).unwrap().ages.era_score,
        circle[2]
    );

    for row in d["everest"].as_array().unwrap() {
        let owner = PlayerId::new(num(&row[1]));
        let mut seen = Discoveries::start(w.state(), owner).unwrap();
        let p = w.state().players().get(owner).unwrap();
        let before = p.ages.era_score;
        for index in [1092, 1176, 1177] {
            assert_eq!(d["start"]["plots"][index]["f"], "FEATURE_EVEREST");
            seen.visit(&p.discovered, w.state().board(), index, false);
        }
        // Each discovery is an isolated control. A fog-only reveal
        // suffices for Everest even without any live sight source.
        w.set_turn(num(&row[0]));
        seen.finish(r, &mut w, owner);
        assert_eq!(
            w.state().players().get(owner).unwrap().ages.era_score - before,
            row[2]
        );
    }
}

#[path = "sites/campus.rs"]
mod campus;
#[path = "sites/industry.rs"]
mod industry;

#[path = "sites/wonders.rs"]
mod wonders;

#[path = "sites/chicago.rs"]
mod chicago;
