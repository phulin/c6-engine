use super::*;
use crate::world::spawn_unit;

fn rink() -> c6_core::ImprovementKind {
    stock_rules()
        .improvements
        .iter()
        .find(|d| d.key == "ice_hockey_rink")
        .unwrap()
        .kind
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_canadian_rinks() {
    let pair = pair();
    let r = stock_rules();
    assert_eq!(
        pair["rinks"],
        serde_json::json!([[751, 834], [754, 838], [764, 933]])
    );
    let damaged = &pair["end"]["plots"][682];
    assert_eq!(damaged["im"], "IMPROVEMENT_ICE_HOCKEY_RINK");
    assert_eq!(damaged["p"], true);
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let canada = PlayerId::new(6);
    w.player_mut(canada).unwrap().leader = Some(Leader::Laurier);
    w.player_mut(canada)
        .unwrap()
        .civics
        .insert(r.improvement(rink()).prereq_civic.unwrap().index());
    let mut reports = Vec::new();
    w.set_turn(205);
    for row in pair["rinks"].as_array().unwrap() {
        let plot = PlotId::new(num(&row[0]));
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            canada,
            UnitId::NONE,
            PlotId::new(num(&row[1])),
            String::new(),
        );
        w.claim_plot_for_city(city, plot);
        let builder = spawn_unit(&mut w, canada, c6_core::UnitKind::Builder, plot, None);
        economy::can_build_improvement(r, w.state(), canada, builder, rink()).unwrap();
        economy::apply_build_improvement(&mut w, builder, plot, rink());
        assert_eq!(economy::city_amenities(r, w.state(), city).improvements, 1);
        let expected = if row[0] == 764 { 400 } else { 600 };
        assert_eq!(
            economy::plot_yields(r, w.state(), plot, Some(canada)).culture,
            expected
        );
        // The third city has other sources of Tourism.
        if row[0] != 764 {
            let c = pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["owner"] == 6 && c["plot"] == row[1])
                .unwrap();
            reports.push((city, &c["Tourism"]));
        }
    }
    for t in 205..=221 {
        w.set_turn(t);
        if t == 206 {
            w.player_mut(canada)
                .unwrap()
                .techs
                .insert(c6_core::TechKind::Flight.index());
        }
        for &(city, report) in &reports {
            assert_eq!(
                culture::city_tourism_per_turn(r, w.state(), city),
                Some(num(&report[t.to_string()]) as i32)
            );
        }
    }
    for t in 215..=217 {
        let total: u32 = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["owner"] == 6)
            .map(|c| num(&c["Tourism"][t.to_string()]))
            .sum();
        assert_eq!(total, 144);
    }
}

#[test]
fn rink_limits_damage_and_stadium_adjacency() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(9, 9, false, Terrain::Snow),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let id = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        81,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    let mut found = |p| {
        crate::lifecycle::apply_found_city(&mut w, id, UnitId::NONE, PlotId::new(p), String::new())
    };
    let first = found(38);
    let second = found(42);
    let p = PlotId::new(40);
    w.claim_plot_for_city(first, p);
    let k = rink();
    let legal = |s: &GameState, p| economy::improvement_site(r, s, id, p, k).is_ok();
    assert!(!legal(w.state(), p));
    w.player_mut(id).unwrap().leader = Some(Leader::Laurier);
    assert!(!legal(w.state(), p));
    w.player_mut(id).unwrap().civics.insert(
        r.civics
            .iter()
            .find(|c| c.key == "colonialism")
            .unwrap()
            .kind
            .index(),
    );
    w.set_terrain(p, Terrain::Plains, false);
    assert!(!legal(w.state(), p));
    w.set_terrain(p, Terrain::Snow, true);
    assert!(legal(w.state(), p));
    assert!(economy::citizens::swap(r, w.state(), id, second, p).is_some());
    w.set_improvement(p, k);
    let tile = |s: &GameState| economy::plot_yields(r, s, p, Some(id));
    let base = tile(w.state());
    assert_eq!(base.culture, 600);
    let stadium = r
        .buildings
        .iter()
        .find(|b| b.key == "stadium")
        .unwrap()
        .kind;
    w.player_mut(id).unwrap().civics.insert(
        r.civics
            .iter()
            .find(|c| c.key == "professional_sports")
            .unwrap()
            .kind
            .index(),
    );
    for (city, site) in [(first, 39), (second, 41)] {
        w.add_city_building(city, stadium);
        w.edit_city(city, |c| {
            c.building_plots.push((stadium, PlotId::new(site)))
        });
    }
    let y = tile(w.state());
    assert_eq!(
        (
            y.food - base.food,
            y.production - base.production,
            y.culture
        ),
        (200, 200, 1000)
    );
    w.pillage_building(first, stadium);
    assert_eq!(tile(w.state()).culture, 1000);
    w.pillage_building(second, stadium);
    assert_eq!(tile(w.state()).culture, 600);
    w.set_improvement_pillaged(p, true);
    assert_eq!(tile(w.state()).culture, 0);
    assert_eq!(economy::city_amenities(r, w.state(), first).improvements, 0);
    assert!(economy::citizens::swap(r, w.state(), id, second, p).is_none());
    assert!(!legal(w.state(), PlotId::new(39)));
    assert!(legal(w.state(), PlotId::new(41)));
}
