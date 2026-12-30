//! T221 closing accounts, separate from earlier postings and worker trials.
use super::*;
use crate::state::diplomacy::{Deal, Terms};
use c6_core::{BuildingKind, GovernmentKind, ResourceKind};
use c6_rules::ResourceClass::{Bonus, Luxury};

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_imported_resources() {
    let pair = pair();
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut cities = Vec::new();
    let mut continents = Vec::new();
    for c in pair["cities"].as_array().unwrap() {
        let plot = num(&c["plot"]);
        let continent = num(&pair["growth"][plot.to_string()]["continent"]);
        if !continents.contains(&continent) {
            continents.push(continent);
        }
        w.set_continent(
            PlotId::new(plot),
            1 + continents.iter().position(|&k| k == continent).unwrap() as u8,
        );
        let id = crate::lifecycle::apply_found_city(
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
        w.edit_city(id, |city| city.population = num(&c["pop"]) as u16);
        cities.push((num(&c["id"]), id));
    }
    closing_amenities(&pair, &mut w, &cities);
    let minors = pair["minor_imports"].as_array().unwrap();
    let mut hosts = Vec::new();
    for (n, row) in minors.iter().enumerate() {
        let owner = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        assert_eq!(owner.index(), n + 8);
        match owner.index() {
            9 => w.player_mut(owner).unwrap().city_state = Some(CityState::Cardiff),
            12 => w.player_mut(owner).unwrap().city_state = Some(CityState::MexicoCity),
            _ => {}
        }
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(num(&row["center"])),
            String::new(),
        );
        hosts.push(city);
        // Include virtual tokens once, without replaying the appointments.
        for (j, count) in row["tokens"].as_array().unwrap().iter().enumerate() {
            if num(count) > 0 {
                let major = PlayerId::new(j as u32);
                w.set_met(major, owner);
                w.add_envoys(major, owner, num(count) as u16);
            }
        }
        let patron = w.state().suzerain(owner).map_or(-1, |p| p.index() as i32);
        assert_eq!(row["patron"], patron);
    }
    strategic_accounts(&pair, w.state().clone(), &cities, &hosts);
    for (n, p) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        let (Some(name), Some(owner)) = (p["r"].as_str(), p["saved_owner"].as_u64()) else {
            continue;
        };
        let city = match owner {
            0 => {
                cities
                    .iter()
                    .find(|(local, _)| p["oc"] == *local)
                    .unwrap()
                    .1
            }
            8..=19 => hosts[owner as usize - 8],
            _ => continue,
        };
        let Some(def) = r.resources.iter().find(|d| {
            name.trim_start_matches("RESOURCE_")
                .eq_ignore_ascii_case(&d.key)
                && matches!(d.class, Bonus | Luxury)
        }) else {
            continue;
        };
        let site = PlotId::new(n as u32);
        w.transfer_territory(city, site);
        w.set_resource(site, def.kind);
        if let Some(key) = p["im"].as_str() {
            let imp = r
                .improvements
                .iter()
                .find(|d| {
                    key.trim_start_matches("IMPROVEMENT_")
                        .eq_ignore_ascii_case(&d.key)
                })
                .unwrap();
            w.set_improvement(site, imp.kind);
            w.set_improvement_pillaged(site, p["p"] == true);
        }
    }
    economy::reconcile_luxury_amenities(&mut w);
    let name = |k| format!("RESOURCE_{}", r.resource(k).key.to_ascii_uppercase());
    let mut terms = Terms::default();
    let mut imported = 0;
    for d in r
        .resources
        .iter()
        .filter(|d| matches!(d.class, Bonus | Luxury))
    {
        let key = name(d.kind);
        let mut transferred = 0;
        for (n, row) in minors.iter().enumerate() {
            let p = w
                .state()
                .players()
                .get(PlayerId::new((8 + n) as u32))
                .unwrap();
            let owned = p
                .allocation_resources
                .iter()
                .find(|b| b.kind == d.kind)
                .map_or(0, |b| b.owned);
            assert_eq!(
                i64::from(owned),
                row["balances"][&key][0].as_i64().unwrap_or_default(),
                "{n} {key}"
            );
            if row["patron"] == 0 {
                transferred += owned;
            }
        }
        let account = &pair["resource_accounts"][&key];
        let saved = |j: usize| account[j].as_i64().unwrap_or_default() as i32;
        let home = w
            .state()
            .players()
            .get(A)
            .unwrap()
            .allocation_resources
            .iter()
            .find(|b| b.kind == d.kind);
        assert_eq!(home.map_or(0, |b| b.imported), transferred, "{key}");
        assert_eq!(home.map_or(0, |b| b.owned), saved(0) + saved(2), "{key}");
        if d.class == Bonus {
            assert_eq!(transferred, saved(1), "{key}");
            imported += transferred;
        } else {
            if saved(2) > 0 {
                terms.give.resources.push((d.kind, saved(2) as u16));
            }
            let other = saved(1) - transferred;
            assert!(other >= 0);
            if other > 0 {
                terms.request.resources.push((d.kind, other as u16));
            }
        }
    }
    assert_eq!(imported, 10);
    // Aggregate the remaining external deliveries, without inferring
    // counterparties, dates or individual agreements.
    w.add_deal(Deal {
        from: A,
        to: PlayerId::new(1),
        active: true,
        expires: 222,
        terms,
    });
    economy::reconcile_resource_changes(&mut w);
    let p = w.state().players().get(A).unwrap();
    for (local, id) in &cities {
        let city = w.state().cities().get(*id).unwrap();
        let center = city.plot.index().to_string();
        let saved = &pair["growth"][&center];
        let a = economy::city_amenities(r, w.state(), *id);
        assert_eq!(saved["civics"], a.civics, "{center}");
        assert_eq!(saved["improvements"], a.improvements, "{center}");
        assert_eq!(saved["governors"], a.governors, "{center}");
        assert_eq!(
            pair["city_power"][&center][0],
            economy::power::free_power(r, w.state(), city) * 256 / 3,
            "{center}"
        );
        let status = economy::power::CityPower::current(r, w.state(), *id).unwrap();
        let load = &pair["city_power"][&center];
        assert_eq!(u32::from(status.required) * 256, num(&load[2]));
        assert_eq!(num(&load[1]), u32::from(status.temporary) * 256);
        assert!(status.free > status.required);
        assert_eq!(status.missing, 0);
        let rows: Vec<_> = status
            .requirements
            .iter()
            .map(|(k, amount)| {
                let name =
                    k.map(|kind| format!("BUILDING_{}", r.building(kind).key.to_ascii_uppercase()));
                serde_json::json!([name, u32::from(*amount) * 256])
            })
            .collect();
        assert_eq!(
            &rows,
            pair["power_consumers"][&center].as_array().unwrap(),
            "{center}"
        );
        assert_eq!(
            a.regional,
            [8, 8, 8, 8, 4, 4, 4, 4, 8, 0, 0, 0, 4, 0, 0][(local & 65535) as usize],
            "{center}"
        );
    }
    let grants = pair["luxury_grants"].as_array().unwrap();
    assert_eq!(p.luxury_allocations.len(), grants.len());
    for ((id, k), row) in p.luxury_allocations.iter().zip(grants) {
        assert_eq!(name(*k), row[1]);
        assert_eq!(
            w.state().cities().get(*id).unwrap().plot,
            PlotId::new(num(&row[0])),
            "{}",
            row[1]
        );
    }
    assert_eq!(
        grants
            .iter()
            .filter(|row| row[0] == 3096)
            .map(|row| row[1].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["RESOURCE_JADE", "RESOURCE_MERCURY", "RESOURCE_OLIVES"]
    );
    // Compare live sources only, without inventing a policy or posting history.
    let mut differences = Vec::new();
    for &(_, id) in &cities {
        let city = w.state().cities().get(id).unwrap();
        let center = city.plot.index();
        let live = economy::other_growth_q8(r, w.state(), city);
        let saved = num(&pair["growth"][center.to_string()]["other_q8"]) as i32;
        if saved != live {
            assert_ne!(w.state().board().continent(city.plot), 1);
            differences.push((center, live, saved));
        }
    }
    assert_eq!(
        differences,
        [
            (3287, 38, 30),
            (3877, 38, 32),
            (3461, 38, 32),
            (824, 38, 37),
            (3471, 38, 37)
        ]
    );
    // With the closing sources, either observed population is constrained.
    // Do not back-solve the opening food bar or an earlier warning date.
    let id = cities.last().unwrap().1;
    let saved = &pair["growth"]["2176"];
    let history = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 2176)
        .unwrap();
    assert_eq!(saved["food_q8"], 2460);
    assert_eq!(saved["other_q8"], 38);
    assert_eq!(saved["housing_civics"], 5);
    assert_eq!(w.state().cities().get(id).unwrap().plot, PlotId::new(2176));
    assert_eq!(economy::city_housing(r, w.state(), id), 13);
    assert_eq!(history["Population"]["221"], 13);
    assert_eq!(history["Population"]["220"], 12);
    w.set_turn(221);
    w.edit_city(id, |c| c.population = 12);
    let mut opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
    opening.food_q8 = i64::from(num(&history["Food"]["220"])) * 256;
    let step = economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
    assert_eq!(step.food_change_q8, 22 * 172);
    assert_eq!(
        w.state().cities().get(id).unwrap().growth_notices.housing,
        Some(num(&saved["notices"][2]))
    );
}

#[test]
fn bonus_import_reallocates_existing_luxuries_without_granting_an_amenity() {
    use c6_rules::{GovernorKind::Amani, GovernorPromotion::Affluence};
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(40, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        240,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let host = minor(&mut w, CityState::BuenosAires);
    let mut found = |player, plot| {
        crate::lifecycle::apply_found_city(
            &mut w,
            player,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        )
    };
    let towns = [82, 88, 94, 100, 106].map(|q| found(A, q));
    let post = found(host, 113);
    w.set_resource(PlotId::new(113), ResourceKind::Diamonds);
    let farm = PlotId::new(114);
    w.set_resource(farm, ResourceKind::Wheat);
    w.set_improvement(farm, c6_core::ImprovementKind::Farm);
    w.edit_governors(A, |g, slots| {
        g.earned[Amani as usize] = 1 | Affluence.bit();
        slots[Amani as usize] = post;
        g.sites.push((Amani, post, Amani.turns_to_establish()));
    });
    let check = |s: &GameState, diamonds, wheat| {
        let p = s.players().get(A).unwrap();
        let imports = |k| {
            p.allocation_resources
                .iter()
                .find(|b| b.kind == k)
                .map_or(0, |b| b.imported)
        };
        assert_eq!(
            (
                imports(ResourceKind::Diamonds),
                imports(ResourceKind::Wheat)
            ),
            (diamonds, wheat)
        );
        assert_eq!(p.luxury_allocations.len(), 4);
        towns.map(|id| s.cities().get(id).unwrap().luxury_amenities)
    };
    economy::reconcile_resource_changes(&mut w);
    // Initially the Palace puts the capital ahead of the other four towns.
    assert_eq!(check(w.state(), 1, 0), [0, 1, 1, 1, 1]);
    w.add_envoys(A, host, 1);
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(check(w.state(), 2, 1), [0, 1, 1, 1, 1]);
    w.edit_city(towns[0], |c| c.population = 7);
    economy::reconcile_resource_changes(&mut w);
    assert_eq!(check(w.state(), 2, 1), [0, 1, 1, 1, 1]);
    w.set_improvement_pillaged(farm, true);
    economy::site_supply_changed(&mut w, farm);
    assert_eq!(check(w.state(), 2, 0), [1, 1, 1, 1, 0]);
    w.set_improvement_pillaged(farm, false);
    economy::site_supply_changed(&mut w, farm);
    assert_eq!(check(w.state(), 2, 1), [1, 1, 1, 1, 0]);
}

// Growth v23 stores only the modifier components. Compute all building
// coverage independently of the saved grants.
fn closing_amenities(pair: &Value, w: &mut WorldMut<'_>, cities: &[(u32, c6_core::CityId)]) {
    let r = stock_rules();
    for key in ["TOTALWARSDECLARED", "TOTALWARSAGAINSTPLAYER"] {
        assert!(pair["graphs"][key].as_array().unwrap().is_empty());
    }
    let p = w.player_mut(A).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|d| d.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    for key in ["republican_legacy", "sports_media"] {
        p.active_policies_mut()
            .push(r.policies.iter().find(|d| d.key == key).unwrap().kind);
    }
    governors::restore(
        pair,
        w,
        &cities.iter().map(|&(_, id)| id).collect::<Vec<_>>(),
    );
    for (&(_, id), c) in cities.iter().zip(pair["cities"].as_array().unwrap()) {
        let lasers = pair["lasers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row[1] == c["plot"] && row[2] == false)
            .count();
        w.edit_city(id, |city| city.terrestrial_lasers = lasers as u16);
        for d in c["districts"].as_array().unwrap() {
            let key = d["type"].as_str().unwrap().trim_start_matches("DISTRICT_");
            if d["complete"] == true
                && matches!(
                    key,
                    "CAMPUS"
                        | "HARBOR"
                        | "OPPIDUM"
                        | "ENTERTAINMENT_COMPLEX"
                        | "WATER_ENTERTAINMENT_COMPLEX"
                        | "AQUEDUCT"
                )
            {
                let kind = r
                    .districts
                    .iter()
                    .find(|b| b.key.eq_ignore_ascii_case(key))
                    .unwrap()
                    .kind;
                districts::complete(w, id, c, kind, num(&d["plot"]));
            }
        }
        for (key, plot) in c["live_buildings"].as_object().unwrap() {
            let key = key.trim_start_matches("BUILDING_");
            if matches!(
                key,
                "GRANARY"
                    | "SEWER"
                    | "UNIVERSITY"
                    | "GOV_TALL"
                    | "ARENA"
                    | "ZOO"
                    | "STADIUM"
                    | "FERRIS_WHEEL"
                    | "AQUARIUM"
                    | "AQUATICS_CENTER"
                    | "RESEARCH_LAB"
                    | "FACTORY"
                    | "BROADCAST_CENTER"
                    | "AIRPORT"
                    | "LIGHTHOUSE"
                    | "SHIPYARD"
                    | "SEAPORT"
            ) {
                let k = r
                    .buildings
                    .iter()
                    .find(|b| b.key.eq_ignore_ascii_case(key))
                    .unwrap()
                    .kind;
                w.add_city_building(id, k);
                w.edit_city(id, |city| {
                    city.building_plots.push((k, PlotId::new(num(plot))))
                });
            }
        }
        for d in c["wonders"].as_array().unwrap() {
            if matches!(
                d["type"].as_str().unwrap(),
                "BUILDING_HANGING_GARDENS" | "BUILDING_BIOSPHERE" | "BUILDING_ESTADIO_DO_MARACANA"
            ) {
                let k = r
                    .wonders
                    .iter()
                    .find(|b| {
                        b.key.eq_ignore_ascii_case(
                            d["type"].as_str().unwrap().trim_start_matches("BUILDING_"),
                        )
                    })
                    .unwrap()
                    .kind;
                let plot = PlotId::new(num(&d["plot"]));
                w.transfer_territory(id, plot);
                w.complete_wonder(k, id, plot);
            }
        }
    }
    for (n, t) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if t["saved_owner"] != 0 {
            continue;
        }
        let Some(name) = t["im"].as_str() else {
            continue;
        };
        let key = name.trim_start_matches("IMPROVEMENT_");
        if matches!(
            key,
            "SKI_RESORT" | "SOLAR_FARM" | "WIND_FARM" | "GEOTHERMAL_PLANT"
        ) {
            let site = PlotId::new(n as u32);
            let id = cities
                .iter()
                .find(|(local, _)| t["oc"] == *local)
                .unwrap()
                .1;
            w.transfer_territory(id, site);
            let kind = r
                .improvements
                .iter()
                .find(|b| b.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            w.set_improvement(site, kind);
            w.set_improvement_pillaged(site, t["p"] == true);
        }
    }
}

#[test]
fn growth_reports_keep_cooldowns_and_follow_population_before_borders() {
    use crate::state::reports::GrowthWarning::*;
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let id =
        crate::lifecycle::apply_found_city(&mut w, A, UnitId::NONE, PlotId::new(44), String::new());
    w.edit_city(id, |c| {
        c.population = 8;
        c.culture_stored = 999;
    });
    for (t, food, expected) in [
        (19, 15, vec![Starvation, Housing, Amenities]),
        (20, 14, vec![FoodFocus]),
        (28, 13, vec![]),
        (29, 13, vec![Starvation, Housing, Amenities]),
        (30, 14, vec![FoodFocus]),
    ] {
        let mut context = crate::SimRuntime::setup();
        context.collect_notices_for(c6_core::PlayerId::new(0));
        let mut w = s.world_mut(&mut context);
        w.set_turn(t);
        let mut y =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
        y.food_q8 = food * 256;
        economy::settle_opening(&mut w, id, y, crate::Activation::Live).unwrap();
        let mut events = Vec::new();
        events.extend_from_slice(context.notices());
        if t == 19 {
            // Reassigning jobs can itself send plot reports before the
            // population signal. Border expansion follows all warnings.
            let population = events
                .iter()
                .position(|e| matches!(e, Notice::CityPopulation(p) if p.population == 7))
                .unwrap();
            let warning = events
                .iter()
                .position(|e| matches!(e, Notice::CityGrowth(_)))
                .unwrap();
            assert!(population < warning, "{events:?}");
            assert!(
                events[warning + 3..].iter().any(|e| {
                    matches!(e, Notice::CityPlot(row)
                    if row.change == crate::state::reports::CityPlotChange::Acquired)
                }),
                "{events:?}"
            );
        }
        assert_eq!(
            events
                .iter()
                .filter_map(|e| match e {
                    Notice::CityGrowth(row) if row.city == id => Some(row.warning),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            expected,
            "T{t}"
        );
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_cardiff_rechecks_harbor_loads() {
    use crate::{diplomacy::influence, economy::power::CityPower};
    let data = pair();
    let r = stock_rules();
    let mut s = opening(&data, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let _ = minor(&mut w, CityState::Granada);
    let cardiff = minor(&mut w, CityState::Cardiff);
    assert_eq!(cardiff.index(), 9);
    let delegation = &data["minor_imports"][1];
    assert_eq!(delegation["center"], 781);
    assert_eq!(
        delegation["tokens"],
        serde_json::json!([8, 0, 0, 0, 0, 7, 6, 0])
    );
    assert_eq!(
        data["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a[1] == "CITY_STATE_INFLUENCE" && a[2] == 9)
            .map(|a| num(&a[0]))
            .collect::<Vec<_>>(),
        [210, 210]
    );

    // Isolate the center sources, omitting the Biosphère and all other
    // generation. Supply the closing buildings before the influence change.
    let mut cities = vec![];
    for row in data["cities"].as_array().unwrap() {
        let plot = num(&row["plot"]);
        let id = crate::lifecycle::apply_found_city(
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        );
        for key in ["lighthouse", "shipyard", "seaport"] {
            if row["live_buildings"][format!("BUILDING_{}", key.to_ascii_uppercase())].is_number() {
                w.add_city_building(id, r.buildings.iter().find(|b| b.key == key).unwrap().kind);
            }
        }
        let sources = data["free_sources"][plot.to_string()].as_array().unwrap();
        let center = sources.iter().find(|v| v[1] == 4 && v[3] == plot).unwrap();
        let buildings = num(&center[2]) - 1;
        assert_eq!(num(&center[0]), 256 * (3 + 2 * buildings));
        cities.push((id, buildings as u16));
    }
    w.player_mut(A).unwrap().set_government(
        r.governments
            .iter()
            .find(|d| d.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    assert_eq!(cities.iter().map(|c| c.1).sum::<u16>(), 18);
    w.set_turn(210);
    for (seat, n) in [(0, 6), (5, 7), (6, 6)] {
        w.add_envoys(PlayerId::new(seat), cardiff, n);
    }
    // The first supplied token ties seat 5. A late Lab in each city is
    // a probe of the recalculation signal, not a purchase reconstruction.
    for &(id, _) in &cities {
        w.edit_city(id, |c| c.ever_generated_power = true);
        economy::create_building(&mut w, id, BuildingKind::ResearchLab);
    }
    let panel = |w: &WorldMut<'_>, city| CityPower::current(r, w.state(), city).unwrap();
    influence::grant(&mut w, A, cardiff, 1);
    assert_eq!(w.state().suzerain(cardiff), None);
    for &(id, _) in &cities {
        assert_eq!(panel(&w, id).required, 0);
    }
    influence::grant(&mut w, A, cardiff, 1);
    assert_eq!(w.state().suzerain(cardiff), Some(A));
    for &(id, buildings) in &cities {
        let p = panel(&w, id);
        assert_eq!(
            (p.free, p.required),
            (3 + 2 * buildings, if buildings > 0 { 3 } else { 0 })
        );
    }
    let home = cities[0].0;
    economy::create_building(&mut w, home, BuildingKind::Factory);
    influence::grant(&mut w, A, cardiff, 1);
    assert_eq!(panel(&w, home).required, 3);
    influence::grant(&mut w, PlayerId::new(5), cardiff, 2);
    let p = panel(&w, home);
    assert_eq!((p.free, p.required, p.missing), (3, 5, 2));
}

// Branch before luxury allocations. Check the saved rates independently of
// prior spending, then check a capped rollover with no other transactions.
fn strategic_accounts(
    pair: &Value,
    mut state: GameState,
    cities: &[(u32, c6_core::CityId)],
    hosts: &[c6_core::CityId],
) {
    use economy::stockpile;
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let records = &pair["strategic_accounts"];
    let kinds: Vec<_> = r
        .resources
        .iter()
        .filter(|d| d.class == c6_rules::ResourceClass::Strategic)
        .map(|d| (d.kind, format!("RESOURCE_{}", d.key.to_ascii_uppercase())))
        .collect();
    assert_eq!(kinds.len(), 7);
    for (n, p) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        let Some(&(kind, _)) = kinds.iter().find(|(_, key)| p["r"] == key.as_str()) else {
            continue;
        };
        let city = match p["saved_owner"].as_u64() {
            Some(0) => cities.iter().find(|(id, _)| p["oc"] == *id).unwrap().1,
            Some(seat @ 8..=19) => hosts[seat as usize - 8],
            _ => continue,
        };
        let plot = PlotId::new(n as u32);
        w.transfer_territory(city, plot);
        if p["strategic_campus"] == true {
            economy::complete_item(
                &mut w,
                city,
                ProductionItem::District {
                    kind: c6_core::DistrictKind::Campus,
                    plot,
                },
            );
        } else if let Some(key) = p["im"].as_str() {
            let imp = r
                .improvements
                .iter()
                .find(|d| {
                    key.trim_start_matches("IMPROVEMENT_")
                        .eq_ignore_ascii_case(&d.key)
                })
                .unwrap();
            w.set_improvement(plot, imp.kind);
            w.set_improvement_pillaged(plot, p["p"] == true);
        } else if p["placed"] == true {
            assert_eq!(n, 3338);
        }
        w.set_resource(plot, kind);
    }
    for &(k, _) in &kinds {
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(r.resource(k).reveal_tech.unwrap().index());
    }
    // Seat 15 has no patron. Supply its own Horse reveal.
    w.player_mut(PlayerId::new(15)).unwrap().techs.insert(
        r.resource(ResourceKind::Horses)
            .reveal_tech
            .unwrap()
            .index(),
    );
    for seat in 8..20 {
        let minor = PlayerId::new(seat);
        let row = &records[seat.to_string()];
        for (k, key) in &kinds {
            let player = w.player_mut(minor).unwrap();
            player.strategic_stock[k.index()] = num(&row[key][0]) as i32;
            player.change_reserved_resource(*k, num(&row[key][2]) as i32);
        }
        economy::collect_strategic_resources(&mut w, minor);
        stockpile::trim(&mut w, minor);
        let player = w.state().players().get(minor).unwrap();
        for (k, key) in &kinds {
            assert_eq!(
                row[key][1],
                player.resource_rate(*k).extracted * 256,
                "seat {seat} {key}"
            );
            assert_eq!(
                row[key][0],
                player.strategic_amount(*k),
                "seat {seat} {key}"
            );
        }
    }
    let p = w.state().players().get(A).unwrap();
    for balance in stockpile::balances(r, w.state(), p) {
        assert_eq!(balance.city_states, p.strategic_amount(balance.resource));
    }
    for (k, n) in [
        (ResourceKind::Horses, 4),
        (ResourceKind::Iron, 4),
        (ResourceKind::Niter, 2),
        (ResourceKind::Aluminum, 2),
    ] {
        assert_eq!(p.strategic_amount(k), n);
    }
    economy::collect_strategic_resources(&mut w, A);
    let p = w.state().players().get(A).unwrap();
    for (k, key) in &kinds {
        assert_eq!(
            records["0"][key][1],
            p.resource_rate(*k).extracted * 256,
            "Gaul {key}"
        );
    }
    // Compare the combined inflows with stock, without inferring any orders.
    for k in [
        ResourceKind::Horses,
        ResourceKind::Iron,
        ResourceKind::Niter,
        ResourceKind::Aluminum,
    ] {
        let key = format!("RESOURCE_{}", r.resource(k).key.to_ascii_uppercase());
        let residual = num(&records["0"][key][0]) as i32 - p.strategic_amount(k);
        assert_eq!(residual, if k == ResourceKind::Aluminum { 0 } else { 50 });
    }
}
