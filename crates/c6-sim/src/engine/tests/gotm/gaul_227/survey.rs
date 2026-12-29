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

fn publish(sim: &mut Simulator) {
    sim.runtime.sync_spatial(&sim.state, &mut sim.deltas);
    sim.publish_sight();
    sim.runtime.sync_spatial(&sim.state, &mut sim.deltas);
}

#[test]
#[ignore = "requires volcanoes_227.py with donor sight and outgoing links"]
fn gotm_227_shared_sight_after_satellite() {
    let data = pair();
    assert_eq!(
        data["survey_shared"],
        serde_json::json!([
            [9, 700, 2],
            [11, 2462, 9],
            [14, 2203, 1],
            [14, 2709, 7],
            [16, 461, 3],
            [16, 547, 5],
            [16, 712, 4]
        ])
    );
    let (r, ids) = stock_rules();
    let mut state = donor_map(&data);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let mut sites = Vec::new();
    for row in data["survey_shared"].as_array().unwrap() {
        let donor = PlayerId::new(num(&row[0]));
        let n = num(&row[1]);
        let site = PlotId::new(n);
        let name = &data["end"]["plots"][n as usize]["r"];
        assert_eq!(name, &data["start"]["plots"][n as usize]["r"]);
        let key = name.as_str().unwrap().strip_prefix("RESOURCE_").unwrap();
        let def = r
            .resources
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .unwrap();
        w.set_resource(site, def.kind);
        if let Some(t) = def.reveal_tech {
            for player in [A, donor] {
                w.player_mut(player).unwrap().insert_tech(t);
            }
        }
        w.set_met(A, donor);
        // Isolate a movable source for the interruption control. The
        // separate count test uses the recorded sites and witnesses.
        let unit = crate::world::spawn_unit(r, &mut w, donor, ids.scout, site, None);
        sites.push((donor, site, def.kind, unit));
    }
    let mut sim = Simulator::from_snapshot(state);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::refresh_all(r, &mut w, &mut sim.runtime);
    w.set_turn(192);
    visibility::survey_world(r, &mut w, A);
    w.set_turn(221);
    for seat in [9, 11, 14, 16] {
        crate::diplomacy::influence::grant(r, &mut w, A, PlayerId::new(seat), 3);
    }
    publish(&mut sim);
    let check = |s: &GameState| {
        for &(donor, plot, kind, _) in &sites {
            for (observer, expected) in [(A, ResourceKind::NONE), (donor, kind)] {
                let p = s.players().get(observer).unwrap();
                assert!(p.visible.contains(plot.index()));
                assert_eq!(
                    p.remembered[plot.index()].resource,
                    expected,
                    "{observer:?} {plot:?}"
                );
            }
        }
    };
    check(sim.state());
    let bytes = serde_json::to_vec(sim.state()).unwrap();
    let mut restored = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap());
    visibility::refresh_all(
        r,
        &mut restored.state.world_mut(&mut restored.deltas),
        &mut restored.runtime,
    );
    check(restored.state());
    // Isolate a Harbor preview beside Cardiff's Crabs. The claim adds
    // overlapping direct sight. It does not interrupt combined sight.
    let mut w = restored.state.world_mut(&mut restored.deltas);
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(3427),
        String::new(),
    );
    let harbor = PlotId::new(701);
    w.claim_plot_for_city(city, harbor);
    publish(&mut restored);
    check(restored.state());
    assert_eq!(
        economy::district_adjacency_yields(r, restored.state(), ids.harbor, harbor).gold,
        0
    );
    // Supply the same city plots once during continuous sight and once
    // after losing and restoring the donor's sight. Only the second
    // sequence reports the deposit to the building and the boost handler.
    let check_rewards = |sim: &mut Simulator, reported: bool| {
        let crabs = PlotId::new(700);
        let rice = PlotId::new(2203);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        let city = crate::lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(616),
            String::new(),
        );
        crate::lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(2204),
            String::new(),
        );
        publish(sim);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        for plot in [crabs, rice] {
            assert_eq!(w.state().board().owner(plot), Some(A));
            assert_eq!(
                w.state().players().get(A).unwrap().remembered[plot.index()]
                    .resource
                    .is_some(),
                reported
            );
        }
        let science = |s: &GameState| economy::plot_yields(r, s, crabs, Some(A)).science;
        let before = science(w.state());
        let aquarium = r
            .buildings
            .iter()
            .find(|b| b.key == "aquarium")
            .unwrap()
            .kind;
        w.add_city_building(city, aquarium);
        assert_eq!(science(w.state()) - before, if reported { 100 } else { 0 });
        w.set_improvement(rice, ids.farm);
        crate::progression::constructed_improvement(r, &mut w, rice);
        assert_eq!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .tech_boosts
                .contains(ids.irrigation.index()),
            reported
        );
    };
    check_rewards(&mut restored, false);
    // On a separate branch let the donor leave and return. Ordinary
    // placement now crosses zero visibility and reports the Crabs.
    let (_, site, kind, unit) = sites[0];
    sim.state
        .world_mut(&mut sim.deltas)
        .move_unit(unit, PlotId::new(3427));
    publish(&mut sim);
    assert!(
        !sim.state
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(site.index())
    );
    sim.state.world_mut(&mut sim.deltas).move_unit(unit, site);
    publish(&mut sim);
    assert_eq!(
        sim.state.players().get(A).unwrap().remembered[site.index()].resource,
        kind
    );
    sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
    let (_, rice, resource, unit) = sites[2];
    assert_eq!(rice, PlotId::new(2203));
    sim.state
        .world_mut(&mut sim.deltas)
        .move_unit(unit, PlotId::new(3427));
    publish(&mut sim);
    sim.state.world_mut(&mut sim.deltas).move_unit(unit, rice);
    publish(&mut sim);
    assert_eq!(
        sim.state.players().get(A).unwrap().remembered[rice.index()].resource,
        resource
    );
    check_rewards(&mut sim, true);
}

#[test]
fn shared_resource_report_depends_on_prior_survey_and_subsequent_research() {
    use c6_state::Board;
    let (r, ids) = stock_rules();
    for surveyed in [false, true] {
        let mut s = GameState::new(
            1,
            1,
            500,
            Board::new(11, 11, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            121,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
        let donor = minor(&mut w, CityState::Cardiff);
        let [wheat, iron] = [60, 61].map(PlotId::new);
        w.set_resource(wheat, ids.wheat);
        w.set_resource(iron, ids.iron);
        w.player_mut(donor).unwrap().insert_tech(ids.bronze_working);
        crate::world::spawn_unit(r, &mut w, donor, ids.scout, wheat, None);
        let mut sim = Simulator::from_snapshot(s);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        visibility::refresh_all(r, &mut w, &mut sim.runtime);
        if surveyed {
            visibility::reveal_capital(r, &mut w, A, wheat);
        }
        crate::diplomacy::influence::grant(r, &mut w, A, donor, 3);
        publish(&mut sim);
        let check = |sim: &Simulator, expected| {
            let p = sim.state.players().get(A).unwrap();
            assert!(p.visible.contains(wheat.index()) && p.visible.contains(iron.index()));
            assert_eq!(
                p.remembered[wheat.index()].resource,
                if surveyed {
                    ResourceKind::NONE
                } else {
                    ids.wheat
                }
            );
            assert_eq!(p.remembered[iron.index()].resource, expected);
        };
        check(&sim, ResourceKind::NONE);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_route(wheat, c6_core::RouteTier::Ancient);
        crate::progression::grant_technology(r, &mut w, A, ids.bronze_working);
        publish(&mut sim);
        check(&sim, ids.iron);
        sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
    }
}

fn donor_map(data: &Value) -> GameState {
    let (r, ids) = stock_rules();
    let mut state = load_map(data, "end", Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for _ in 8..=16 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
    }
    state
}

#[test]
#[ignore = "requires volcanoes_227.py with the closing unit sight arrays"]
fn gotm_227_domestic_and_shared_improvement_counts() {
    let data = pair();
    let (r, ids) = stock_rules();
    let mut state = donor_map(&data);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let plots = data["end"]["plots"].as_array().unwrap();
    let donors = [9, 11, 14, 16];
    for seat in [0, 9, 11, 14, 16] {
        let owner = PlayerId::new(seat);
        let mut centers = Vec::new();
        if seat == 0 {
            for c in data["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["owner"] == 0)
            {
                centers.push((num(&c["id"]), num(&c["plot"])));
            }
        } else {
            w.set_met(A, owner);
            centers.push((0, num(&data["minor_imports"][seat as usize - 8]["center"])));
        }
        for (local, at) in centers {
            let city = crate::lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                owner,
                UnitId::NONE,
                PlotId::new(at),
                String::new(),
            );
            for (index, p) in plots.iter().enumerate() {
                if p["saved_owner"] != seat || seat == 0 && p["oc"] != local {
                    continue;
                }
                let plot = PlotId::new(index as u32);
                w.transfer_territory(city, plot);
                if let Some(name) = p["im"].as_str() {
                    let key = name.strip_prefix("IMPROVEMENT_").unwrap();
                    let kind = r
                        .improvements
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key))
                        .unwrap_or_else(|| panic!("{name}"))
                        .kind;
                    w.set_improvement(plot, kind);
                    if p["p"] == true {
                        w.set_improvement_pillaged(plot, true);
                    }
                }
            }
        }
    }
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::refresh_all(r, &mut w, &mut sim.runtime);
    for (seat, total) in [(0, 5595), (9, 154), (11, 112), (14, 140), (16, 140)] {
        let mut expected = vec![0; plots.len()];
        for row in data["stationary_sight"][seat.to_string()]
            .as_array()
            .unwrap()
        {
            expected[num(&row[0]) as usize] = num(&row[1]);
        }
        assert_eq!(expected.iter().sum::<u32>(), total);
        for (i, count) in expected.into_iter().enumerate() {
            assert_eq!(
                sim.runtime.sight_paths[seat][i].visible, count,
                "seat {seat} plot {i}"
            );
        }
    }
    // Only four saved unit footprints touch the seven deposits. Supply
    // their closing placements, then grant the four links after a survey.
    for row in data["survey_witnesses"].as_array().unwrap() {
        let key = row[2].as_str().unwrap().strip_prefix("UNIT_").unwrap();
        let kind = r
            .units
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .unwrap()
            .kind;
        crate::world::spawn_unit(
            r,
            &mut w,
            PlayerId::new(num(&row[0])),
            kind,
            PlotId::new(num(&row[1])),
            None,
        );
    }
    publish(&mut sim);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::survey_world(r, &mut w, A);
    for seat in donors {
        crate::diplomacy::influence::grant(r, &mut w, A, PlayerId::new(seat), 3);
    }
    publish(&mut sim);
    for row in data["survey_shared"].as_array().unwrap() {
        let i = num(&row[1]) as usize;
        for seat in [0, num(&row[0]) as usize] {
            assert_eq!(
                sim.runtime.sight_paths[seat][i].visible,
                num(&row[2]),
                "seat {seat} plot {i}"
            );
        }
    }
    // Cardiff's sole border at 699 and its Lumber Mill both see 700.
    // Removing only the Mill keeps the shared tile in view.
    let mill = PlotId::new(699);
    sim.state
        .world_mut(&mut sim.deltas)
        .set_improvement(mill, c6_core::ImprovementKind::NONE);
    publish(&mut sim);
    for seat in [0, 9] {
        assert_eq!(sim.runtime.sight_paths[seat][700].visible, 1);
    }
}

#[test]
fn improvement_sight_survives_annexation_and_border_sight_survives_removal() {
    let (r, ids) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(11, 11, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        121,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ));
    let donor = minor(&mut w, CityState::Cardiff);
    let [center, site, edge] = [57, 60, 61].map(PlotId::new);
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        donor,
        UnitId::NONE,
        center,
        String::new(),
    );
    // Satisfy the three-envoy territory entitlement away from the test site.
    w.claim_plot_for_city(city, PlotId::new(55));
    w.claim_plot_for_city(city, PlotId::new(46));
    w.claim_plot_for_city(city, PlotId::new(44));
    w.set_resource(edge, ids.wheat);
    w.set_improvement_by(site, ids.mine, Some(donor));
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::refresh_all(r, &mut w, &mut sim.runtime);
    visibility::survey_world(r, &mut w, A);
    let mut cold = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        crate::diplomacy::influence::grant(r, &mut w, A, donor, 3);
        w.claim_plot_for_city(city, site);
        w.set_improvement_pillaged(site, true);
        publish(game);
        for actor in [donor, A] {
            assert_eq!(
                game.runtime.sight_paths[actor.index()][edge.index()].visible,
                2
            );
        }
        game.state
            .world_mut(&mut game.deltas)
            .set_improvement(site, c6_core::ImprovementKind::NONE);
        publish(game);
        for actor in [donor, A] {
            assert_eq!(
                game.runtime.sight_paths[actor.index()][edge.index()].visible,
                1
            );
            assert!(
                game.state
                    .players()
                    .get(actor)
                    .unwrap()
                    .visible
                    .contains(edge.index())
            );
        }
        assert!(
            game.state.players().get(A).unwrap().remembered[edge.index()]
                .resource
                .is_none()
        );
        game.state.world_mut(&mut game.deltas).remove_city(city);
        publish(game);
        assert!(
            !game
                .state
                .players()
                .get(A)
                .unwrap()
                .visible
                .contains(edge.index())
        );
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
#[ignore = "requires volcanoes_227.py with explicit hidden visibility counts"]
fn gotm_227_detection_after_the_last_placement() {
    let data = pair();
    let (r, ids) = stock_rules();
    let s = load_map(&data, "end", Leader::Ambiorix);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::refresh_all(r, &mut w, &mut sim.runtime);
    let privateer = r.units.iter().find(|d| d.key == "privateer").unwrap().kind;
    // Supply one placement per domain. The save gives the excess counts
    // but does not identify any removed unit or date its last placement.
    let sea = crate::world::spawn_unit(r, &mut w, A, privateer, PlotId::new(3348), None);
    let land = crate::world::spawn_unit(r, &mut w, A, ids.scout, PlotId::new(3352), None);
    publish(&mut sim);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    crate::lifecycle::destroy_unit(r, &mut w, sea).unwrap();
    crate::lifecycle::destroy_unit(r, &mut w, land).unwrap();
    publish(&mut sim);
    let mut expected = vec![0; 4536];
    let mut water = 0;
    for plot in data["retained_detection"].as_array().unwrap() {
        let i = num(plot) as usize;
        expected[i] = 1;
        water += usize::from(data["end"]["plots"][i]["w"] == true);
    }
    assert_eq!((water, expected.iter().sum::<u32>()), (8, 14));
    for (i, count) in expected.into_iter().enumerate() {
        let path = sim.runtime.sight_paths[0][i];
        assert_eq!((path.visible, path.detected), (0, count), "plot {i}");
    }
    sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
#[ignore = "requires volcanoes_227.py with closing donor reports"]
fn gotm_227_donor_reports_after_patron_research() {
    let data = pair();
    let (r, ids) = stock_rules();
    let mut state = donor_map(&data);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let mut sites = Vec::new();
    let aluminum = PlotId::new(1758);
    let district = PlotId::new(1674);
    let radio = r.resource(ids.aluminum).reveal_tech.unwrap();
    for row in data["donor_missing"].as_array().unwrap() {
        let donor = PlayerId::new(num(&row[0]));
        let n = num(&row[1]);
        let plot = PlotId::new(n);
        assert_eq!(data["end"]["plots"][n as usize]["r"], row[3]);
        let kind = match n {
            2713 => ids.uranium,
            1758 => ids.aluminum,
            2789 => r.archaeology.as_ref().unwrap().shipwreck,
            _ => unreachable!(),
        };
        w.set_met(A, donor);
        if plot == aluminum {
            assert_eq!(data["end"]["plots"][1758]["im"], "IMPROVEMENT_MINE");
            let center = PlotId::new(num(&data["minor_imports"][4]["center"]));
            let city = crate::lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                donor,
                UnitId::NONE,
                center,
                String::new(),
            );
            w.claim_plot_for_city(city, aluminum);
            w.claim_plot_for_city(city, district);
            w.set_improvement(aluminum, ids.mine);
        } else {
            // Isolate one sight source per site. The save does not date
            // the start of the donor's sight or of patronage.
            let unit = if n == 2789 { ids.galley } else { ids.scout };
            crate::world::spawn_unit(r, &mut w, donor, unit, plot, None);
            if let Some(t) = r.resource(kind).reveal_tech {
                w.player_mut(A).unwrap().insert_tech(t);
            }
            if let Some(c) = r.resource(kind).reveal_civic {
                w.player_mut(A).unwrap().insert_civic(c);
            }
        }
        w.set_resource(plot, kind);
        sites.push((donor, plot, kind));
    }
    assert_eq!(sites.len(), 3);
    let mut sim = Simulator::from_snapshot(state);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::refresh_all(r, &mut w, &mut sim.runtime);
    for &(donor, _, _) in &sites {
        crate::diplomacy::influence::grant(r, &mut w, A, donor, 3);
    }
    publish(&mut sim);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let mexico = PlayerId::new(12);
    let stock = |s: &GameState| {
        [A, mexico].map(|id| s.players().get(id).unwrap().strategic_amount(ids.aluminum))
    };
    economy::collect_strategic_resources(r, &mut w, mexico);
    assert_eq!(stock(w.state()), [0, 0]);
    w.set_turn(170);
    crate::progression::grant_technology(r, &mut w, A, radio);
    // Patron research reveals a foreign deposit but cannot credit its plot count.
    assert_eq!(stock(w.state()), [0, 0]);
    economy::collect_strategic_resources(r, &mut w, mexico);
    assert_eq!(stock(w.state()), [2, 0]);
    publish(&mut sim);
    let check = |s: &GameState| {
        for &(donor, plot, kind) in &sites {
            let p = s.players().get(donor).unwrap();
            assert!(s.sees_resource(p, r.resource(kind)));
            assert!(p.visible.contains(plot.index()));
            assert_eq!(p.remembered[plot.index()].resource, ResourceKind::NONE);
            assert_eq!(
                s.players().get(A).unwrap().remembered[plot.index()].resource,
                kind
            );
        }
    };
    check(sim.state());
    let bytes = serde_json::to_vec(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap());
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::refresh_all(r, &mut w, &mut sim.runtime);
    check(w.state());
    let production = |s: &GameState| {
        economy::district_adjacency_yields(r, s, ids.industrial_zone, district).production
    };
    let before = production(w.state());
    // The donor's own discovery credits its patron separately from collection.
    crate::progression::grant_technology(r, &mut w, mexico, radio);
    assert_eq!(stock(w.state()), [3, 0]);
    assert_eq!(
        w.state()
            .players()
            .get(mexico)
            .unwrap()
            .resource_rate(ids.aluminum)
            .extracted,
        2
    );
    publish(&mut sim);
    assert_eq!(production(sim.state()), before + 100);
    sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
}
