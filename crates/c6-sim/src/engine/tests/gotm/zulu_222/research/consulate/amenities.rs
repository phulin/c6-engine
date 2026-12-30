//! Submitted resources and Growth balances are independent observations.
use super::super::super::wetlands::{capital_sites, restore_wonder};
use super::*;
use crate::diplomacy::{influence, weariness};
use crate::state::congress::{Resolution, Target};
use c6_core::{ImprovementKind, ResourceKind};

#[test]
#[ignore = "requires GOTM 222 submission and Resources v16"]
fn gotm_222_empire_amenities_after_potala() {
    use c6_rules::GovernorKind::*;
    let pair = read("C6_GOTM_222");
    let data = read("C6_GOTM_222_RATINGS");
    let rows = &data["production"]["science"];
    let ledger = &data["amenities"];
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let muscat = minor(&mut w, CityState::Muscat);
    w.add_envoys(a, muscat, 3);
    w.set_turn(211);
    let records = pair["cities"].as_array().unwrap();
    let mut ids = vec![];
    for row in records {
        let q = num(&row["plot"]);
        let src = &rows[q.to_string()];
        let city = found(&mut w, if q == 2602 { 4 } else { 0 }, q);
        ids.push((q, city));
        if q == 2602 {
            capital_sites(&mut w, &pair, row, city);
            continue;
        }
        for d in row["districts"].as_array().unwrap() {
            let key = match d["type"].as_str().unwrap() {
                "DISTRICT_DAM" => "dam",
                "DISTRICT_COMMERCIAL_HUB" => "commercial_hub",
                "DISTRICT_ENTERTAINMENT_COMPLEX" => "entertainment_complex",
                "DISTRICT_CAMPUS" => "campus",
                _ => continue,
            };
            if d["complete"] == true {
                district(&mut w, city, key, num(&d["plot"]));
            }
        }
        for (key, site) in src["amenities"]["buildings"].as_object().unwrap() {
            match key.as_str() {
                "palace" => assert!(
                    w.state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .has_building(building(key))
                ),
                "alhambra" | "colosseum" => restore_wonder(&mut w, &pair, city, num(site)),
                _ => economy::create_building(&mut w, city, building(key)),
            }
        }
        if q == 1510 {
            restore_wonder(&mut w, &pair, city, 1509);
        }
        if q == 2026 {
            economy::create_building(&mut w, city, building("gov_tall"));
        }
        w.edit_city(city, |c| {
            c.original_owner = PlayerId::new(num(&src["original"]));
            c.occupied = src["occupied"] == 1;
            c.population = row["population"]["210"].as_u64().unwrap_or(6) as u16;
        });
    }
    let id = |q| ids.iter().find(|x| x.0 == q).unwrap().1;
    let plots = pair["end"]["plots"].as_array().unwrap();
    for (j, tile) in plots.iter().enumerate() {
        let plot = PlotId::new(j as u32);
        if tile["o"] != 0 || tile["p"] == true {
            continue;
        }
        let kind = match tile["im"].as_str() {
            Some("IMPROVEMENT_PLANTATION") => ImprovementKind::Plantation,
            Some("IMPROVEMENT_CAMP") => ImprovementKind::Camp,
            Some("IMPROVEMENT_PASTURE") => ImprovementKind::Pasture,
            Some("IMPROVEMENT_SKI_RESORT") => ImprovementKind::SkiResort,
            _ => continue,
        };
        let owner = records.iter().find(|row| row["id"] == tile["oc"]).unwrap();
        w.transfer_territory(id(num(&owner["plot"])), plot);
        w.set_improvement(plot, kind);
    }
    for (hire, governor) in data["actions"]["hires"]
        .as_array()
        .unwrap()
        .iter()
        .zip([Pingala, Liang, Magnus, Moksha, Reyna, Amani, Victor])
    {
        let city = id(num(&hire["plot"]));
        w.assign_governor(a, governor, city);
        w.edit_governors(a, |g, _| {
            g.sites.push((governor, city, num(&hire["turns"]) as u8))
        });
    }
    // Use the lower boundaries of the two loss bands before decay.
    // The T211 combat between activation and submission isn't recorded.
    for (seat, at_war, points) in [(3, false, 3200 + 200), (4, true, 2800 + 50)] {
        let rival = PlayerId::new(seat);
        w.set_met(a, rival);
        if at_war {
            w.set_war(a, rival, true);
        }
        w.change_weariness(a, rival, points);
    }
    weariness::settle(&mut w, a);
    for &(q, city) in &ids {
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            u64::from(c.weariness_amenities),
            ledger["losses"][q.to_string()].as_u64().unwrap_or_default(),
            "{q}"
        );
        if q != 2602 {
            let pop = rows[q.to_string()]["worked"].as_array().unwrap().len();
            w.edit_city(city, |c| c.population = pop as u16);
        }
    }
    // Supply net balances, excluding the last Quarry. The source of
    // each imported copy does not affect the ordinary four-city cap.
    for (name, balance) in ledger["supply"].as_object().unwrap() {
        let k = r
            .resources
            .iter()
            .find(|d| d.key == name.as_str())
            .unwrap()
            .kind;
        let n = num(&balance[0]) + num(&balance[1]) - u32::from(name == "marble");
        w.player_mut(a)
            .unwrap()
            .free_luxuries_mut()
            .push((k, n as _));
        if balance[3] == 1 {
            w.edit_congress(|c| {
                c.resolutions.push(Resolution {
                    target: Target::Luxury(k),
                    support: false,
                })
            });
        }
    }
    let mut p = w.player_mut(a).unwrap();
    p.change_government(
        r.governments
            .iter()
            .find(|g| g.key == "fascism")
            .unwrap()
            .kind,
        208,
        None,
    );
    for key in ["liberalism", "republican_legacy"] {
        p.active_policies_mut()
            .push(r.policies.iter().find(|d| d.key == key).unwrap().kind);
    }
    drop(p);
    economy::allocate_luxuries(&mut w, a);
    assert_eq!(economy::city_amenities(r, w.state(), id(1578)).civics, 2);
    crate::lifecycle::ownership::transfer_at_population(&mut w, id(2602), a, 50, 8);
    let mut actual = vec![];
    for &(q, city) in &ids {
        let v = economy::city_amenities(r, w.state(), city);
        let local = &rows[q.to_string()]["amenities"];
        assert_eq!(
            [v.improvements, v.city_states, v.governors, v.civics],
            [
                num(&local["improvements"]) as i32,
                num(&local["minor"]) as i32,
                num(&local["governor"]) as i32,
                0
            ],
            "{q} {v:?}"
        );
    }
    for &(city, k) in &w.state().players().get(a).unwrap().luxury_allocations {
        actual.push((
            r.resource(k).key.as_str(),
            w.state().cities().get(city).unwrap().plot.raw(),
        ));
    }
    let mut expected = vec![];
    for &k in &r.resource_order {
        let name = r.resource(k).key.as_str();
        if let Some(group) = ledger["grants"][name].as_array() {
            for q in group {
                expected.push((name, num(q)));
            }
        }
    }
    assert_eq!(expected.len(), 48);
    assert_eq!(actual, expected);
}

#[test]
#[ignore = "requires GOTM 222 Hub layout"]
fn gotm_222_last_hub_restores_damage_without_pillaging_again() {
    let pair = read("C6_GOTM_222");
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let m = minor(&mut w, CityState::Muscat);
    found(&mut w, 0, 1578);
    w.add_envoys(a, m, 3);
    let city = found(&mut w, 4, 2238);
    let row = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["plot"] == 2238)
        .unwrap();
    for d in row["districts"].as_array().unwrap() {
        let key = d["type"]
            .as_str()
            .unwrap()
            .strip_prefix("DISTRICT_")
            .unwrap()
            .to_ascii_lowercase();
        district(&mut w, city, &key, num(&d["plot"]));
    }
    let hub = w.state().board().district(PlotId::new(2310)).unwrap();
    assert_eq!(
        w.state().cities().get(city).unwrap().districts.last(),
        Some(&hub)
    );
    // Controlled damage variation. The submitted Hub is intact.
    w.edit_district(hub, |d| d.pillaged = true);
    transfer(&mut w, city, a, 50);
    let grant = |s: &GameState| economy::city_amenities(r, s, city).city_states;
    assert_eq!(grant(w.state()), 1);
    for event in 0..4 {
        let mut restored: GameState =
            serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
        let mut context = crate::SimRuntime::setup();
        let mut t = restored.world_mut(&mut context);
        match event {
            0 => {
                t.edit_district(hub, |d| d.pillaged = false);
                assert_eq!(grant(t.state()), 1);
                t.edit_district(hub, |d| d.pillaged = true);
            }
            1 => t.remove_district(hub),
            2 => {
                let b = PlayerId::new(1);
                t.set_met(b, m);
                influence::grant(&mut t, b, m, 3);
                influence::grant(&mut t, a, m, 1);
            }
            _ => district(&mut t, city, "aqueduct", 2239),
        }
        assert_eq!(grant(t.state()), 0, "event {event}");
    }
}

#[test]
fn muscat_imports_rank_before_the_token_signal() {
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = add(&mut w, PlayerKind::Major);
    let b = add(&mut w, PlayerKind::Major);
    let m = minor(&mut w, CityState::Muscat);
    w.set_met(b, m);
    let cities = [11, 15, 38, 61, 65].map(|q| found(&mut w, 0, q));
    let hub = cities[0];
    district(&mut w, hub, "commercial_hub", 12);
    w.edit_city(hub, |c| c.population = 5);
    w.player_mut(a)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Toys, 1));
    // The minor's second copy changes supply without increasing the cap.
    w.player_mut(m)
        .unwrap()
        .free_luxuries_mut()
        .push((ResourceKind::Toys, 1));
    let grants = |s: &GameState| cities.map(|id| s.cities().get(id).unwrap().luxury_amenities);
    influence::grant(&mut w, a, m, 3);
    assert_eq!(economy::city_amenities(r, w.state(), hub).city_states, 1);
    assert_eq!(grants(w.state()), [1, 1, 1, 1, 0]);
    economy::allocate_luxuries(&mut w, a);
    assert_eq!(grants(w.state()), [0, 1, 1, 1, 1]);
    influence::grant(&mut w, b, m, 3);
    assert_eq!(economy::city_amenities(r, w.state(), hub).city_states, 0);
    assert_eq!(grants(w.state()), [0, 1, 1, 1, 1]);
    // No import event on the next lead change.
    w.player_mut(m).unwrap().free_luxuries_mut().clear();
    w.edit_city(hub, |c| c.population = 9);
    influence::grant(&mut w, a, m, 1);
    assert_eq!(grants(w.state()), [0, 1, 1, 1, 1]);
    economy::allocate_luxuries(&mut w, a);
    assert_eq!(grants(w.state()), [1, 1, 1, 1, 0]);
}
