//! A satellite surveys terrain without providing a resource report.
use super::*;
use crate::visibility;
use c6_core::ResourceKind;

#[test]
#[ignore = "requires volcanoes_227.py with the seat zero resource layer"]
fn gotm_227_satellite_and_resource_visibility() {
    let data = pair();
    let (r, ids) = stock_rules();
    let mut state = opening(&data, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let launch = data["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row[1] == "SPACE_RACE_PROJECT_COMPLETED" && row[2] == "PROJECT_LAUNCH_EARTH_SATELLITE"
        })
        .unwrap();
    assert_eq!(launch[0], 192);
    w.set_turn(num(&launch[0]));
    let hidden = data["survey_hidden"].as_array().unwrap();
    assert_eq!(hidden.len(), 78);
    let mut stable = Vec::new();
    for row in hidden {
        let n = num(row);
        let deposit = &data["end"]["plots"][n as usize]["r"];
        if deposit == "RESOURCE_ANTIQUITY_SITE" {
            continue;
        }
        assert_eq!(deposit, &data["start"]["plots"][n as usize]["r"]);
        let key = deposit.as_str().unwrap().strip_prefix("RESOURCE_").unwrap();
        let def = r
            .resources
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .unwrap();
        let plot = PlotId::new(n);
        w.set_resource(plot, def.kind);
        // Even granting the prerequisite cannot substitute for visibility.
        if let Some(t) = def.reveal_tech {
            w.player_mut(A).unwrap().insert_tech(t);
        }
        stable.push(plot);
    }
    assert_eq!(stable.len(), 74);
    visibility::survey_world(r, &mut w, A);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.discovered.count_ones(), 4536);
    for plot in stable {
        assert!(!p.visible.contains(plot.index()));
        assert_eq!(p.remembered[plot.index()].resource, ResourceKind::NONE);
    }

    // Isolate adjacency before and after the first live report. This
    // hypothetical site isn't one of Gaul's submitted Harbors.
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(976),
        String::new(),
    );
    let harbor = PlotId::new(809);
    w.claim_plot_for_city(city, harbor);
    let gold = |s: &GameState| economy::district_adjacency_yields(r, s, ids.harbor, harbor).gold;
    assert_eq!(gold(w.state()), 0);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    for site in [725, 808, 810] {
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.remembered[site].resource, ids.fish);
    }
    assert_eq!(gold(w.state()), 300);
    rt.verify_matches_rebuild(w.state()).unwrap();
}

#[test]
#[ignore = "requires volcanoes_227.py with seat zero improvement reports"]
fn gotm_227_improvement_reports_without_resource_sight() {
    let data = pair();
    let (r, _) = stock_rules();
    let mut state = opening(&data, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let rows = data["survey_improvements"].as_array().unwrap();
    assert_eq!(rows.len(), 14);
    // Supply the deposits before mapping. Test the ordering in which
    // improvements arrive later. The submission does not date those builds.
    for row in rows {
        let n = num(&row[0]);
        let name = &data["end"]["plots"][n as usize]["r"];
        assert_eq!(name, &data["start"]["plots"][n as usize]["r"]);
        let key = name.as_str().unwrap().strip_prefix("RESOURCE_").unwrap();
        let kind = r
            .resources
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .unwrap()
            .kind;
        w.set_resource(PlotId::new(n), kind);
    }
    w.set_turn(192);
    visibility::survey_world(r, &mut w, A);
    for row in rows {
        let n = num(&row[0]);
        let i = n as usize;
        let plot = PlotId::new(n);
        let key = row[1]
            .as_str()
            .unwrap()
            .strip_prefix("IMPROVEMENT_")
            .unwrap();
        let kind = r
            .improvements
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .unwrap()
            .kind;
        let mut expected = w.state().players().get(A).unwrap().remembered[i];
        assert!(expected.improvement.is_none());
        assert!(expected.resource.is_none());
        w.set_improvement(plot, kind);
        expected.improvement = kind;
        let p = w.state().players().get(A).unwrap();
        assert!(!p.visible.contains(i));
        assert_eq!(p.remembered[i], expected, "{n}");
    }
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    rt.verify_matches_rebuild(w.state()).unwrap();
    rt.verify_navigation(r, w.state()).unwrap();
}

#[test]
#[ignore = "requires volcanoes_227.py with the foreign construction moments"]
fn gotm_227_satellite_then_foreign_tunnel_and_solar_farm() {
    let data = pair();
    let (r, _) = stock_rules();
    let mut state = opening(&data, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let builds = &data["survey_builds"];
    assert_eq!(
        builds,
        &serde_json::json!([
            [205, 1, 2382, "IMPROVEMENT_MOUNTAIN_TUNNEL"],
            [219, 1, 2304, "IMPROVEMENT_SOLAR_FARM"]
        ])
    );
    w.set_turn(192);
    visibility::survey_world(r, &mut w, A);
    for row in builds.as_array().unwrap() {
        w.set_turn(num(&row[0]));
        let plot = PlotId::new(num(&row[2]));
        let key = row[3]
            .as_str()
            .unwrap()
            .strip_prefix("IMPROVEMENT_")
            .unwrap();
        let kind = r
            .improvements
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .unwrap()
            .kind;
        if r.improvement(kind).tunnel {
            w.set_route(plot, c6_core::RouteTier::Railroad);
        }
        w.set_improvement_by(plot, kind, Some(PlayerId::new(num(&row[1]))));
    }
    w.set_turn(221);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let p = w.state().players().get(A).unwrap();
    for row in builds.as_array().unwrap() {
        let i = num(&row[2]) as usize;
        assert!(!p.visible.contains(i));
        let m = p.remembered[i];
        assert!(m.improvement.is_some());
        assert_eq!(
            format!(
                "IMPROVEMENT_{}",
                r.improvement(m.improvement).key.to_ascii_uppercase()
            ),
            row[3]
        );
        assert_eq!(m.route, c6_core::RouteTier::None);
    }
    rt.verify_matches_rebuild(w.state()).unwrap();
    rt.verify_navigation(r, w.state()).unwrap();
}

#[test]
#[ignore = "requires volcanoes_227.py with road reports"]
fn gotm_227_survey_does_not_quote_hidden_roads() {
    use crate::movement::{self, NavView};
    use c6_core::{MovementPoints as Mp, RouteTier};
    let data = pair();
    let (r, ids) = stock_rules();
    let mut state = opening(&data, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let centers = data["survey_centers"].as_array().unwrap();
    assert_eq!(centers.len(), 49);
    // Supply only the guaranteed minimum at completion, without
    // reconstructing any foreign era changes or city territories.
    for q in centers {
        w.set_route(PlotId::new(num(q)), RouteTier::Ancient);
    }
    w.set_turn(192);
    visibility::survey_world(r, &mut w, A);
    let p = w.state().players().get(A).unwrap();
    for q in centers {
        let i = num(q) as usize;
        assert!(p.discovered.contains(i) && !p.visible.contains(i));
        assert_eq!(p.remembered[i].route_tier(), RouteTier::None);
    }

    // Separate control using the submitted corridor. Supply the roads
    // before a fresh survey and a scout with sight through 2027 only.
    let mut state = load_map(&data, "end", Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [start, next, edge, goal] = [2025, 2026, 2027, 2028].map(PlotId::new);
    w.set_route(start, RouteTier::Railroad);
    for q in [next, edge, goal] {
        w.set_route(q, RouteTier::Modern);
    }
    visibility::survey_world(r, &mut w, A);
    let unit = crate::world::spawn_unit(r, &mut w, A, ids.scout, start, None);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let p = w.state().players().get(A).unwrap();
    assert!(p.visible.contains(2027) && !p.visible.contains(2028));
    let remaining = |s: &GameState, rt: &mut SimRuntime, view| {
        let path = movement::route(r, s, rt, unit, goal, view, usize::MAX).unwrap();
        let at = path.last().unwrap();
        assert_eq!(at.turn, 0);
        at.remaining
    };
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(&restored, w.state());
    for s in [w.state(), &restored] {
        let mut runtime = SimRuntime::rebuild(s);
        let moves = s.units().get(unit).unwrap().movement;
        assert_eq!(
            remaining(s, &mut runtime, NavView::Actual),
            moves - Mp::ONE - Mp::HALF
        );
        assert_eq!(
            remaining(s, &mut runtime, NavView::Observed(A)),
            moves - Mp::from_whole(2)
        );
        runtime.verify_navigation(r, s).unwrap();
    }
    w.move_unit(unit, next);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    assert_eq!(
        w.state().players().get(A).unwrap().remembered[2028].route,
        RouteTier::Modern
    );
    assert_eq!(
        remaining(w.state(), &mut rt, NavView::Observed(A)),
        remaining(w.state(), &mut rt, NavView::Actual)
    );
    rt.verify_matches_rebuild(w.state()).unwrap();
    rt.verify_navigation(r, w.state()).unwrap();
}
