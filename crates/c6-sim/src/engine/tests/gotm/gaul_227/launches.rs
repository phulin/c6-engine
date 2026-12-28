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
}
