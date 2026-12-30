use super::*;
use crate::state::MomentKey;
use c6_core::{CityId, ResourceKind, Yields};

pub(super) fn restore_eruption(pair: &Value, w: &mut WorldMut<'_>) {
    assert_eq!(pair["start"]["plots"][3252]["r"], "RESOURCE_STONE");
    assert!(pair["end"]["plots"][3252]["r"].is_null());
    w.set_resource(PlotId::new(3252), ResourceKind::NONE);
    for site in [3252, 3085] {
        assert_eq!(pair["end"]["plots"][site]["f"], "FEATURE_VOLCANIC_SOIL");
        let plot = PlotId::new(site as u32);
        w.set_feature(plot, Feature::VolcanicSoil);
        w.add_fertility(plot, Yields::whole(1, 0, 0, 0, 0, 0));
    }
}
pub(super) fn start_route(w: &mut WorldMut<'_>, origin: CityId, destination: CityId) {
    let (r, i) = stock_rules();
    // Foreign Trade was supplied without a civic completion.
    w.player_mut(A).unwrap().set_trade_capacity(1);
    let path = [3338, 3339, 3340, 3425, 3426, 3427].map(PlotId::new);
    w.update_player_sight(A, |s, _, _| {
        for p in path {
            s.discovered.insert(p.index());
        }
    });
    w.remember_itinerary(origin, destination, path.to_vec());
    let trader = crate::world::spawn_unit(r, w, A, i.trader, path[0], None);
    let route = economy::trade::prepare_route(r, w.state(), A, trader, destination).unwrap();
    assert_eq!(route.path, path);
    economy::trade::apply_establish_route(r, i, w, route);
    assert_eq!(
        economy::trade::city_trade_route_yields(r, w.state(), origin),
        Yields::whole(2, 1, 0, 0, 0, 0)
    );
}
fn score(s: &GameState) -> u32 {
    s.players().get(A).unwrap().ages.era_score
}
pub(super) fn improve_iron(w: &mut WorldMut<'_>, second: CityId) {
    let (r, i) = stock_rules();
    let site = PlotId::new(3085);
    assert_eq!(w.state().board().resource(site), Some(i.iron));
    w.transfer_territory(second, site);
    let builder = crate::world::spawn_unit(r, w, A, i.builder, site, None);
    economy::can_build_improvement(r, w.state(), A, builder, i.mine).unwrap();
    let before = score(w.state());
    economy::apply_build_improvement(r, i, w, builder, site, i.mine);
    assert!(
        w.state()
            .history()
            .contains(&(A, MomentKey::DisasterFertility))
    );
    assert_eq!(score(w.state()), before + 1);
    let output = |n| economy::plot_yields(r, w.state(), PlotId::new(n), Some(A));
    assert_eq!(output(3085) - output(3506), Yields::whole(1, 0, 0, 1, 0, 0));
}

fn found(w: &mut WorldMut<'_>, player: PlayerId, center: u32) {
    let (r, i) = stock_rules();
    crate::lifecycle::apply_found_city(
        r,
        i,
        w,
        player,
        UnitId::NONE,
        PlotId::new(center),
        String::new(),
    );
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_first_named_volcano_follows_eyjafjallajokull() {
    let pair = pair();
    let moments = pair["gaul_moments"].as_array().unwrap();
    let awards = |turn: i64, plot: i64| {
        moments
            .iter()
            .filter(|m| {
                m["turn"] == turn
                    && m["x"].as_i64().unwrap() + 84 * m["y"].as_i64().unwrap() == plot
            })
            .map(|m| (m["kind"].as_str().unwrap(), num(&m["score"])))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        awards(80, 3424),
        [("MOMENT_DISTRICT_CONSTRUCTED_FIRST_UNIQUE", 4)]
    );
    assert_eq!(
        awards(95, 3085),
        [(
            "MOMENT_IMPROVEMENT_CONSTRUCTED_ON_DISASTER_YIELD_TILE_FIRST",
            1
        )]
    );
    assert_eq!(
        pair["volcano_3168"],
        serde_json::json!([
            [2, 1, 0, 1, 0, 0],
            [2, 1, 0, 0, 0, 0],
            [3, 0, 0, 0, 0, 0],
            [2, 1, 0, 1, 0, 0]
        ])
    );
    let snow = awards(198, 4335);
    let hills = awards(203, 2176);
    assert_eq!(
        snow,
        [
            ("MOMENT_CITY_BUILT_NEAR_NATURAL_WONDER", 3),
            ("MOMENT_CITY_BUILT_ON_SNOW", 1)
        ]
    );
    assert_eq!(
        hills,
        [
            ("MOMENT_CITY_BUILT_BECAME_LARGEST_CIV_BY_MARGIN", 3),
            ("MOMENT_CITY_BUILT_NEAR_OTHER_CIV_CITY", 1),
            ("MOMENT_CITY_BUILT_NEAR_VOLCANO", 1)
        ]
    );
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let rival = PlayerId::new(7);
    // Only the largest rival and the neighbor are needed for these
    // comparisons. Use each city's 203 population sample as presence.
    for seat in [6, 7] {
        let owner = PlayerId::new(seat);
        for c in pair["city_entities"].as_array().unwrap() {
            if c["owner"] == seat && c["Population"]["203"].is_number() {
                found(&mut w, owner, num(&c["plot"]));
            }
        }
        assert_eq!(
            w.state().players().get(owner).unwrap().cities.len(),
            if seat == 6 { 12 } else { 11 }
        );
    }
    let eye = PlotId::new(4504);
    assert!(
        w.state()
            .climate()
            .disasters
            .volcanoes
            .iter()
            .any(|v| v.plot == eye)
    );
    let key = MomentKey::SettledNearWonder(w.state().board().natural_wonder(eye).unwrap());
    for c in pair["cities"].as_array().unwrap() {
        let turn = num(&c["appeared"]);
        w.set_turn(turn);
        if turn == 203 {
            let other = PlotId::new(2514);
            assert_eq!(w.state().city_at_plot(other).unwrap().1.owner, rival);
            w.set_met(A, rival);
            w.update_player_sight(A, |s, _, _| {
                s.discovered.insert(other.index());
            });
            w.discover_hazards(PlotId::new(2178));
        }
        let before = score(w.state());
        found(&mut w, A, num(&c["plot"]));
        if turn == 198 || turn == 203 {
            let source = if turn == 198 { &snow } else { &hills };
            assert_eq!(
                score(w.state()) - before,
                source.iter().map(|m| m.1).sum::<u32>()
            );
            assert!(w.state().history().contains(&(A, key)));
            assert_eq!(
                w.state()
                    .history()
                    .contains(&(A, MomentKey::SettledNearVolcano)),
                turn == 203
            );
        }
    }
}

#[test]
fn last_volcano_in_range_must_have_a_name() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(9, 9, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_player(Player::new(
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
    let center = PlotId::new(40);
    let mut ring = w.state().board().geometry().neighborhood(center, 2).skip(1);
    let first = ring.next().unwrap();
    let last = ring.last().unwrap();
    let wonder = r
        .natural_wonders
        .iter()
        .position(|d| d.name == "Mount Vesuvius")
        .unwrap();
    for (named, natural, expected) in [
        (false, false, false),
        (true, false, true),
        (false, true, false),
    ] {
        let mut branch = w.state().clone();
        let mut context = crate::SimRuntime::setup();
        let mut trial = branch.world_mut(&mut context);
        trial.set_feature(first, Feature::Volcano);
        trial.discover_hazards(first);
        if natural {
            trial.set_natural_wonder(last, NaturalWonderKind::new(wonder as u16));
        }
        trial.set_feature(last, Feature::Volcano);
        if named {
            trial.discover_hazards(last);
        }
        found(&mut trial, A, 40);
        assert_eq!(
            trial
                .state()
                .history()
                .contains(&(A, MomentKey::SettledNearVolcano)),
            expected
        );
    }
}
