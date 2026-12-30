//! Compare the saved BuildQueue factors with a controlled loss of Granada.
use super::*;
use crate::diplomacy::influence;
use c6_core::CityId;
use c6_rules::CityStateCategory::{Industrial, Militaristic};

fn rates(s: &GameState, city: CityId) -> [i32; 3] {
    let schedule = economy::envoys::Schedule::new(stock_rules().0, s, A);
    let c = s.cities().get(city).unwrap();
    [Industrial, Militaristic, Industrial].map(|kind| schedule.production_q8(c, Some(kind)) + 256)
}

fn found(w: &mut WorldMut<'_>, plot: u32) -> CityId {
    let (r, i) = stock_rules();
    crate::lifecycle::apply_found_city(r, i, w, A, UnitId::NONE, PlotId::new(plot), String::new())
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_kilwa_at_granada() {
    let data = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&data, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let granada = minor(&mut w, CityState::Granada);
    assert_eq!(data["granada"], granada.index());
    let rival = PlayerId::new(7);
    let row = &data["minor_imports"][0];
    assert_eq!(row["tokens"], serde_json::json!([10, 0, 0, 1, 0, 0, 3, 9]));
    let cities: Vec<_> = data["cities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| found(&mut w, num(&c["plot"])))
        .collect();
    let host = cities[4];
    assert_eq!(data["cities"][4]["wonders"][0]["plot"], 3118);
    for name in [CityState::Cardiff, CityState::HongKong] {
        let other = minor(&mut w, name);
        w.add_envoys(A, other, 3);
    }
    // Hold the other categories fixed. Only the closing token counts
    // and the pair of leading influence reports on 218 are observed.
    for (seat, n) in [(0, 8), (3, 1), (6, 3), (7, 7)] {
        w.add_envoys(PlayerId::new(seat), granada, n);
    }
    w.complete_wonder(r.suzerainty_wonder.unwrap(), host, PlotId::new(3118));
    let unit = ProductionItem::Unit(i.builder);
    order(&mut w, host, unit);
    let opening =
        |s: &GameState| economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), host);
    let before = opening(w.state());
    assert_eq!(rates(w.state(), host), [332, 294, 332]);
    influence::grant(r, &mut w, rival, granada, 1);
    assert_eq!(rates(w.state(), host), [332, 255, 332]);
    influence::grant(r, &mut w, rival, granada, 1);
    w.set_turn(218);
    assert_eq!(
        data["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a[0] == 218 && a[1] == "CITY_STATE_INFLUENCE" && a[2] == 8)
            .count(),
        2
    );
    influence::grant(r, &mut w, A, granada, 1);
    assert_eq!(rates(w.state(), host), [332, 255, 332]);
    influence::grant(r, &mut w, A, granada, 1);
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    for &id in &cities {
        let center = restored.cities().get(id).unwrap().plot.index().to_string();
        assert_eq!(
            data["kilwa_rates"][center],
            serde_json::json!(rates(&restored, id))
        );
    }
    let after = opening(&restored);
    assert_eq!(before.overflow_cap_q8, after.overflow_cap_q8);
    assert!(before.production_q8 > after.production_q8);
    assert_eq!(
        economy::production_yield(r, &restored, host, unit),
        after.yields.production
    );
}

#[test]
fn kilwa_withdraws_shared_and_local_production_separately() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(12, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            96,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
    let host = found(&mut w, 38);
    let other = found(&mut w, 45);
    let site = PlotId::new(39);
    let mut minors = vec![];
    for name in [
        CityState::Cardiff,
        CityState::Brussels,
        CityState::Auckland,
        CityState::Kabul,
    ] {
        let id = minor(&mut w, name);
        w.add_envoys(A, id, 3);
        minors.push(id);
    }
    w.complete_wonder(r.suzerainty_wonder.unwrap(), host, site);
    let rival = PlayerId::new(1);
    influence::grant(r, &mut w, rival, minors[0], 3);
    assert_eq!(rates(w.state(), host), [332, 294, 332]);
    influence::grant(r, &mut w, rival, minors[1], 3);
    assert_eq!(rates(w.state(), host), [293, 294, 293]);
    assert_eq!(rates(w.state(), other), [255, 256, 255]);
    influence::grant(r, &mut w, A, minors[1], 1);
    assert_eq!(rates(w.state(), host), [331, 294, 331]);
    economy::wonders::set_damage(r, &mut w, site, true);
    economy::wonders::set_damage(r, &mut w, site, true);
    assert_eq!(rates(w.state(), host), [253, 255, 253]);
    assert_eq!(rates(w.state(), other), [254, 256, 254]);
    economy::wonders::set_damage(r, &mut w, site, false);
    assert_eq!(rates(w.state(), host), [329, 293, 329]);
    assert_eq!(rates(w.state(), other), [292, 256, 292]);
}
