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
