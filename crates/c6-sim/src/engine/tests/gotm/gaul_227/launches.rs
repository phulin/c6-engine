//! The project counters and four moment dates survive independently of
//! launch cities, order costs and power dispatch. Gossip dates each launch.
use super::*;
use crate::progression::space;
use c6_state::{
    ProductionItem::Project,
    intelligence::{Gossip, Occurrence},
};

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_launch_history_and_expedition_distance() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    crate::traits::initialize(r, &mut w, A, r.leader(Some(Leader::Ambiorix)).unwrap());
    let capital = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(3427),
        String::new(),
    );
    districts::complete(&mut w, capital, &pair["cities"][0], i.spaceport, 3680);
    // Restore prior discovery awards only. The two remaining discoveries
    // are recorded immediately before the Satellite award on turn 192.
    let discoveries = pair["gaul_moments"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == "MOMENT_FIND_NATURAL_WONDER")
        .collect::<Vec<_>>();
    let mut survey_score = 0;
    for first in pair["wonder_firsts"].as_array().unwrap() {
        let feature = num(&first[1]);
        let site = match feature {
            6 => 535,
            13 => 3538,
            19 => 4504,
            25 => 1103,
            39 => 2067,
            _ => unreachable!(),
        };
        let wonder = w.state().board().natural_wonder(PlotId::new(site)).unwrap();
        let key = c6_state::MomentKey::DiscoveredWonder(wonder);
        w.remember_moment(PlayerId::new(num(&first[0]) as _), key);
        let own = discoveries
            .iter()
            .find(|m| m["extra"][0][1] == feature)
            .unwrap();
        if num(&own["turn"]) < 192 {
            w.remember_moment(A, key);
        } else {
            assert_eq!(own["turn"], 192);
            survey_score += num(&own["score"]);
        }
    }
    assert_eq!(survey_score, 2);
    let baseline = w.state().players().get(A).unwrap().buildings_constructed;
    assert_eq!(baseline, 1); // Palace
    let rt = SimRuntime::rebuild(w.state());
    let counts = &pair["project_counts"];
    let mut signals = pair["actions"].as_array().unwrap().iter().filter(|row| {
        row[1] == "PROJECT_STARTED"
            || row[1] == "SPACE_RACE_PROJECT_COMPLETED"
            || (row[0] == 192 && row[1] == "FIND_NATURAL_WONDER")
            || (row[0] == 200 && row[1] == "CULTUREVATE_CIVIC")
    });
    let mut expected = vec![];
    let civic = |key| r.civics.iter().find(|d| d.key == key).unwrap().kind;
    w.set_turn(186);
    actions::contact(&mut w, 0);
    w.player_mut(A).unwrap().set_era(Era::Information);
    for (turn, key, kind, award) in [
        (
            192,
            "LAUNCH_EARTH_SATELLITE",
            i.earth_satellite,
            "SATELLITE_LAUNCH",
        ),
        (200, "LAUNCH_MOON_LANDING", i.moon_landing, "MOON_LANDING"),
        (209, "LAUNCH_MARS_BASE", i.mars_colony, "MARS"),
        (212, "LAUNCH_EXOPLANET_EXPEDITION", i.exoplanet, "EXOPLANET"),
    ] {
        let name = format!("MOMENT_PROJECT_FOUNDED_{award}_FIRST_IN_WORLD");
        let moment = pair["gaul_moments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["kind"] == name)
            .unwrap();
        assert_eq!(moment["turn"], turn);
        let project = format!("PROJECT_{key}");
        let start = signals.next().unwrap();
        assert_eq!(start[1], "PROJECT_STARTED");
        assert_eq!(start[2], project);
        let first = num(&start[0]);
        assert!(first < turn);
        expected.push((first, Gossip::Project(kind)));
        w.set_turn(first);
        w.player_mut(A)
            .unwrap()
            .insert_tech(r.project(kind).prereq_tech.unwrap());
        order(&mut w, capital, Project(kind));
        // Supply one point at first investment and the remaining cost on
        // completion. The save does not split credits between these dates.
        assert_eq!(
            economy::credit_production(r, &mut w, &rt, capital, 100),
            None
        );
        let cost = w
            .state()
            .cities()
            .get(capital)
            .unwrap()
            .active_order()
            .unwrap()
            .cost;
        w.set_turn(turn);
        if turn == 192 {
            for _ in 0..2 {
                let row = signals.next().unwrap();
                assert_eq!(row[1], "FIND_NATURAL_WONDER");
                let plot = pair["start"]["plots"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .position(|p| p["f"] == row[2])
                    .unwrap();
                let wonder = w
                    .state()
                    .board()
                    .natural_wonder(PlotId::new(plot as u32))
                    .unwrap();
                expected.push((num(&row[0]), Gossip::Discovery(wonder)));
            }
        }
        if turn == 200 {
            for name in ["cold_war", "space_race"] {
                let row = signals.next().unwrap();
                assert_eq!(row[2], format!("CIVIC_{}", name.to_uppercase()));
                expected.push((num(&row[0]), Gossip::Civic(civic(name))));
            }
            crate::progression::grant_civic(r, &mut w, A, civic("cold_war"));
            // Supply one Culture remaining to isolate completion ordering.
            let race = civic("space_race");
            let price = crate::progression::civic_cost(w.state(), r.civic(race));
            let mut p = w.player_mut(A).unwrap();
            p.set_current_civic(Some(race));
            p.set_civic_progress_precise(
                race.index(),
                i64::from(price - 100) * c6_state::income::CENT,
            );
        }
        let row = signals.next().unwrap();
        assert_eq!(
            row,
            &serde_json::json!([turn, "SPACE_RACE_PROJECT_COMPLETED", project])
        );
        expected.push((turn, Gossip::SpaceProject(kind)));
        let score = |s: &GameState| s.players().get(A).unwrap().ages.era_score;
        let start = score(w.state());
        assert_eq!(
            economy::credit_production(r, &mut w, &rt, capital, cost - 100),
            Some(Project(kind))
        );
        assert_eq!(
            num(&moment["score"]) + if turn == 192 { survey_score } else { 0 },
            score(w.state()) - start
        );
        assert_eq!(
            counts[key],
            w.state()
                .players()
                .get(A)
                .unwrap()
                .project_completions(kind)
        );
        assert!(economy::can_produce(r, w.state(), capital, Project(kind)).is_err());
    }
    // Join the gossip dates to the v5 host order and supply adequate power.
    let mut signals = signals.peekable();
    let mut hosts = vec![(3427, capital)];
    for n in [1, 2, 12] {
        let row = &pair["cities"][n];
        let center = num(&row["plot"]);
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        let port = row["districts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["type"] == "DISTRICT_SPACEPORT")
            .unwrap();
        districts::complete(&mut w, id, row, i.spaceport, num(&port["plot"]));
        hosts.push((center, id));
    }
    let rt = SimRuntime::rebuild(w.state());
    let mut launches = pair["lasers"].as_array().unwrap().iter();
    w.player_mut(A)
        .unwrap()
        .insert_tech(r.project(i.terrestrial_laser).prereq_tech.unwrap());
    w.player_mut(A).unwrap().strategic_stock_mut()[i.aluminum.index()] = 30;
    for turn in 213..=221usize {
        w.set_turn(turn as u32);
        let distance = w
            .state()
            .players()
            .get(A)
            .unwrap()
            .space
            .expedition_distance;
        assert_eq!(pair["turns"][turn - 1]["stats"]["ScienceVP"], distance);
        space::advance(r, &mut w, A, &mut Vec::new());
        while signals.peek().is_some_and(|row| row[0] == turn) {
            let row = signals.next().unwrap();
            assert_eq!(row[1], "SPACE_RACE_PROJECT_COMPLETED");
            let launch = launches.next().unwrap();
            let city = hosts
                .iter()
                .find(|(center, _)| launch[1] == *center)
                .unwrap()
                .1;
            let kind = if launch[2] == true {
                i.lagrange_laser
            } else {
                i.terrestrial_laser
            };
            assert_eq!(
                row[2],
                if launch[2] == true {
                    "PROJECT_ORBITAL_LASER"
                } else {
                    "PROJECT_TERRESTRIAL_LASER"
                }
            );
            expected.push((turn as u32, Gossip::SpaceProject(kind)));
            economy::can_produce(r, w.state(), city, Project(kind)).unwrap();
            economy::complete_item(r, &mut w, &rt, city, Project(kind));
            w.edit_city(city, |c| c.power_supplied = c.required_power(r));
        }
    }
    assert!(launches.next().is_none() && signals.next().is_none());
    let actual = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|entry| match entry {
            Occurrence::Incident(item)
                if item.subject == A
                    && matches!(
                        item.kind,
                        Gossip::SpaceProject(_)
                            | Gossip::Project(_)
                            | Gossip::Discovery(_)
                            | Gossip::Civic(_)
                    ) =>
            {
                Some((item.turn, item.kind))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
    for ((_, city), expected) in hosts.into_iter().zip([4, 2, 2, 8]) {
        assert_eq!(
            w.state().cities().get(city).unwrap().terrestrial_lasers,
            expected
        );
    }
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        counts["ORBITAL_LASER"],
        p.project_completions(i.lagrange_laser)
    );
    assert_eq!(
        counts["TERRESTRIAL_LASER"],
        p.project_completions(i.terrestrial_laser)
    );
    let distance = u32::from(p.space.expedition_distance);
    let speed = u32::from(space::speed(r, w.state(), A));
    assert_eq!(
        pair["expedition_q8"],
        serde_json::json!([distance * 256, speed * 256])
    );
    assert_eq!((distance, speed), (50, 18));
    assert_eq!(w.state().pending_victory().unwrap().turn, 221);
    let rockets = p.buildings_constructed - baseline;
    assert_eq!(rockets, 21);
    assert_eq!(
        w.state().cities().get(capital).unwrap().buildings.count(),
        1
    );
    conversions(&pair, &mut w, rockets);
}

// The project counts, city histories and locations identify both hosts
// and final fuels. The dates and relative order between hosts are inputs.
fn conversions(pair: &Value, w: &mut WorldMut<'_>, rockets: u32) {
    let (r, i) = stock_rules();
    let zone = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(i.industrial_zone);
    let initial = w.state().players().get(A).unwrap().buildings_constructed;
    for (n, site, source, next) in [
        (3, 3093, i.coal_plant, Some(i.nuclear_plant)),
        (8, 2841, i.oil_plant, None),
    ] {
        let row = &pair["cities"][n];
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        );
        districts::complete(w, id, row, zone, site);
        for b in [i.workshop, i.factory, source] {
            w.add_city_building(id, b);
        }
        let rt = SimRuntime::rebuild(w.state());
        for target in next.into_iter().chain([i.coal_plant]) {
            let def = r.projects.iter().find(|p| {
                matches!(p.plant, Some(c6_rules::PlantProject::Convert { create, .. }) if create == target)
            }).unwrap();
            w.player_mut(A)
                .unwrap()
                .insert_tech(def.prereq_tech.unwrap());
            let item = Project(def.kind);
            economy::can_produce(r, w.state(), id, item).unwrap();
            economy::complete_item(r, w, &rt, id, item);
            let c = w.state().cities().get(id).unwrap();
            assert_eq!(c.building_plot(target), Some(PlotId::new(site)));
            assert_eq!(c.buildings.count(), 3);
        }
        assert_eq!(row["live_buildings"]["BUILDING_COAL_POWER_PLANT"], site);
        assert_eq!(
            w.state()
                .cities()
                .get(id)
                .unwrap()
                .building_plot(i.coal_plant),
            Some(PlotId::new(site))
        );
    }
    let p = w.state().players().get(A).unwrap();
    let conversions = p.buildings_constructed - initial;
    assert_eq!(conversions, 3);
    for def in r
        .projects
        .iter()
        .filter(|d| matches!(d.plant, Some(c6_rules::PlantProject::Convert { .. })))
    {
        assert_eq!(
            pair["project_counts"][def.key.to_ascii_uppercase()],
            p.project_completions(def.kind)
        );
    }
    // Count only still-located original constructions. Their final
    // replacement plants are included, so each conversion contributes
    // one more event for the displaced building.
    let mut located = 0;
    let mut wonders = 0;
    for c in pair["cities"].as_array().unwrap() {
        let live = c["live_buildings"].as_object().unwrap();
        assert!(live.keys().all(|k| !k.ends_with("_ROCKET")));
        located += live.len() as u32;
        wonders += c["wonders"].as_array().unwrap().len() as u32;
    }
    let total = pair["graphs"]["TOTALBUILDINGSBUILT"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[1].as_f64().unwrap() as u32)
        .sum::<u32>();
    let ordinary = pair["turns"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["stats"]["BuildingsConstructed"].as_u64())
        .sum::<u64>();
    assert_eq!(ordinary, 199);
    assert_eq!(pair["turns"][191]["stats"]["BuildingsConstructed"], 1);
    assert_eq!(pair["turns"][217]["stats"]["BuildingsConstructed"], 14);
    assert_eq!(ordinary as u32, located + conversions + rockets);
    assert_eq!((located, wonders, total), (175, 10, 209));
    assert_eq!(located + wonders + conversions + rockets, total);
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_project_rates_and_fair() {
    use crate::progression::government;
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let hk = minor(&mut w, CityState::HongKong);
    w.add_envoys(A, hk, 3);
    let rows = pair["cities"].as_array().unwrap();
    let mut cities = Vec::new();
    let port = r
        .buildings
        .iter()
        .find(|b| b.key == "seaport")
        .unwrap()
        .kind;
    for (n, row) in rows.iter().enumerate() {
        let center = num(&row["plot"]);
        let city = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        cities.push(city);
        let has_port = row["live_buildings"]["BUILDING_SEAPORT"].is_number();
        assert_eq!(
            has_port,
            pair["integrated"]
                .as_array()
                .unwrap()
                .contains(&row["plot"])
        );
        if has_port && n != 12 {
            w.add_city_building(city, port);
        }
        if n < 4 {
            let campus = row["districts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["type"] == "DISTRICT_CAMPUS")
                .unwrap();
            districts::complete(&mut w, city, row, i.campus, num(&campus["plot"]));
        }
    }
    w.set_turn(221);
    let mut p = w.player_mut(A).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    let future = r.techs.iter().find(|d| d.repeatable).unwrap().kind;
    p.insert_tech(future);
    for t in r
        .techs
        .iter()
        .filter(|d| d.kind != future)
        .take(num(&pair["turns"][220]["techs"]) as usize - 1)
    {
        p.insert_tech(t.kind);
    }
    assert_eq!(pair["future_tech"], serde_json::json!([9778, 9840]));
    p.repeat_tech();
    governors::restore(&pair, &mut w, &cities);
    // Supply two removals before 3131 has its Seaport. Earlier card
    // changes and site availability are not in the closing registry.
    let card = r
        .policies
        .iter()
        .find(|d| d.key == "integrated_space_cell")
        .unwrap()
        .kind;
    for _ in 0..2 {
        w.player_mut(A).unwrap().active_policies_mut().push(card);
        government::retract_policy_modifiers(r, &mut w, A, card);
        w.player_mut(A).unwrap().remove_policy(0);
    }
    w.add_city_building(cities[12], port);
    w.player_mut(A).unwrap().active_policies_mut().push(card);
    let grants = r
        .projects
        .iter()
        .find(|d| d.key == "campus_research_grants")
        .unwrap()
        .kind;
    let rt = SimRuntime::rebuild(w.state());
    for (&city, row) in cities.iter().zip(rows) {
        let expected = &pair["project_rates"][num(&row["plot"]).to_string()];
        for (index, k) in [
            grants,
            i.earth_satellite,
            i.moon_landing,
            i.mars_colony,
            i.exoplanet,
            i.lagrange_laser,
            i.terrestrial_laser,
        ]
        .into_iter()
        .enumerate()
        {
            let item = Project(k);
            let c = w.state().cities().get(city).unwrap();
            let cost = i64::from(economy::city_production_cost_hundredths(
                r,
                w.state(),
                c,
                item,
            )) / 100;
            let scale = i64::from(num(&expected[index]));
            let threshold = (cost * 256 * 256 + scale - 1) / scale;
            for (rate, turns) in [(threshold - 1, 2), (threshold, 1)] {
                assert_eq!(
                    economy::production_turns_q8(r, w.state(), c, item, rate, 0),
                    Some(turns),
                    "{} {k:?}",
                    row["plot"]
                );
            }
        }
    }
    fair(&pair, &mut w, &rt, &cities[..4], grants);
}

fn fair(
    pair: &Value,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    cities: &[c6_core::CityId],
    grants: c6_core::ProjectKind,
) {
    use c6_rules::{CompetitionKind::WorldsFair, GreatPersonClass as G};
    use c6_state::congress::{Competition, Entrant, Stage};
    let (r, _) = stock_rules();
    let earned = &pair["gaul_gp"][1];
    let last: i32 = G::TIMELINE
        .iter()
        .enumerate()
        .filter(|(_, k)| **k != G::Prophet)
        .map(|(j, _)| num(&earned[j]) as i32 / 256)
        .sum();
    assert_eq!(last, 514);
    // Restore the implied earlier score. Separate four compatible
    // Campus completions from the supplied remainder of this activation.
    let score = num(&pair["fair"][0]) as i32;
    w.edit_congress(|c| {
        c.competitions.push(Competition {
            kind: WorldsFair,
            stage: Stage::Active,
            start: 210,
            end: 240,
            entrants: vec![Entrant {
                player: A,
                score: score - last,
            }],
        })
    });
    let passive = 70;
    for (j, class) in G::TIMELINE.into_iter().enumerate() {
        let amount = if class == G::Scientist {
            passive * 256
        } else {
            num(&earned[j])
        };
        w.change_person_points_precise(A, class, i64::from(amount) * 25);
    }
    for &city in cities {
        order(w, city, Project(grants));
        assert_eq!(economy::credit_production(r, w, rt, city, 100), None);
        let q = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap();
        assert_eq!(i64::from(q.progress) * 64 + i64::from(q.fraction), 407 * 25);
        assert_eq!(
            economy::credit_production(r, w, rt, city, 50000),
            Some(Project(grants))
        );
    }
    assert_eq!(
        w.state()
            .congress()
            .competition(WorldsFair)
            .unwrap()
            .score(A),
        Some(score)
    );
    assert_eq!(
        w.state().players().get(A).unwrap().gp_earned[G::Scientist as usize],
        30800
    );
}
