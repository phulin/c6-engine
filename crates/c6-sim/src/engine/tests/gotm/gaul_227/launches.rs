//! The project counters and four moment dates survive independently of
//! launch cities, order costs, power dispatch and the dates of the lasers.
use super::*;
use crate::progression::space;
use c6_state::ProductionItem::Project;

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
        w.set_turn(turn);
        w.player_mut(A)
            .unwrap()
            .insert_tech(r.project(kind).prereq_tech.unwrap());
        let score = |s: &GameState| s.players().get(A).unwrap().ages.era_score;
        let start = score(w.state());
        economy::can_produce(r, w.state(), capital, Project(kind)).unwrap();
        economy::complete_item(r, &mut w, &rt, capital, Project(kind));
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
    // Use a single powered host and grant projects after each activation.
    // The distance changes constrain only the combined active speed.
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
        let lasers = match turn {
            218 => 12,
            219 => 1,
            220 => 3,
            221 => 1,
            _ => 0,
        };
        for n in 0..lasers {
            let kind = if turn == 219 && n == 0 {
                i.lagrange_laser
            } else {
                i.terrestrial_laser
            };
            economy::can_produce(r, w.state(), capital, Project(kind)).unwrap();
            economy::complete_item(r, &mut w, &rt, capital, Project(kind));
        }
        w.edit_city(capital, |c| c.power_supplied = c.required_power(r));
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
