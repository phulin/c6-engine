use super::*;
use crate::state::climate::{Consumption, Fuel, Lowland::*, MapSize};
use crate::{GameEvent, climate};
use c6_core::{GovernmentKind, ResourceKind};

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_sea_level_and_late_founding() {
    let pair = pair();
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let rows = pair["lowlands"].as_array().unwrap();
    let barrier = r
        .buildings
        .iter()
        .find(|d| d.blocks_coastal_flooding)
        .unwrap()
        .kind;
    let found = |w: &mut WorldMut<'_>, owner, q| {
        let id = crate::lifecycle::apply_found_city(
            w,
            PlayerId::new(owner),
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        );
        if pair["cities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["plot"] == q && c["live_buildings"]["BUILDING_FLOOD_BARRIER"] == q)
        {
            w.add_city_building(id, barrier);
        }
        id
    };
    // Use final assignments except for the city whose first population
    // sample is later than the one-meter event.
    for row in rows {
        let q = PlotId::new(num(&row[0]));
        w.set_lowland(
            q,
            [OneMeter, TwoMeters, ThreeMeters][num(&row[1]) as usize - 1],
        );
        if row[5].is_null() || row[5] == 1315 {
            continue;
        }
        let center = num(&row[5]);
        let id = w
            .state()
            .city_at_plot(PlotId::new(center))
            .map(|(id, _)| id)
            .unwrap_or_else(|| found(&mut w, num(&row[4]), center));
        if center != num(&row[0]) {
            w.transfer_territory(id, q);
        }
        if let Some(name) = pair["end"]["plots"][q.index()]["im"].as_str() {
            let k = r
                .improvements
                .iter()
                .find(|d| format!("IMPROVEMENT_{}", d.key.to_uppercase()) == name)
                .unwrap()
                .kind;
            w.set_improvement(q, k);
        }
    }
    // Hold the closing pre-activation ledger fixed to force the three
    // recorded events. It cannot determine earlier threshold crossings.
    {
        let c = w.climate_mut();
        c.map_size = Some(MapSize::Standard);
        c.modifier_percent = num(&pair["climate_tail"][3]) as i32;
        restore_fuel(&pair, c);
    };
    for (seat, value) in pair["current_footprints"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let state = w.state();
        let a = state.climate().account(PlayerId::new(seat as u32));
        assert_eq!(a.map_or(0, |a| a.co2(r, state.game_speed(), false)), *value);
    }
    assert_eq!(
        w.state().climate().total_co2(r, w.state().game_speed()),
        4770
    );
    let moments = pair["gaul_moments"].as_array().unwrap();
    let mitigation = moments
        .iter()
        .find(|m| m["kind"] == "MOMENT_MITIGATED_COASTAL_FLOOD")
        .unwrap();
    let center =
        PlotId::new(num(&mitigation["y"]) * num(&pair["end"]["width"]) + num(&mitigation["x"]));
    let city = w.state().city_at_plot(center).unwrap().0;
    for (index, turn) in pair["sea_events"].as_array().unwrap().iter().enumerate() {
        let phase = index as u8 + 1;
        let moment = moments
            .iter()
            .find(|m| m["kind"] == "MOMENT_CLIMATE_CHANGE_PHASE" && m["turn"] == *turn)
            .unwrap();
        w.set_turn(num(turn));
        let mut events = Vec::new();
        climate::advance_events(&mut w);
        events.extend(w.runtime_mut().take_events());
        assert_eq!(events.pop(), Some(GameEvent::ClimatePhaseChanged { phase }));
        if mitigation["turn"] == *turn {
            assert_eq!(num(&mitigation["serial"]) + 1, num(&moment["serial"]));
            assert_eq!(
                events.pop(),
                Some(GameEvent::CoastalFloodMitigated {
                    player: A,
                    city,
                    center,
                    lowland: TwoMeters,
                    era_score: num(&mitigation["score"])
                })
            );
        }
        assert!(events.is_empty());
        assert_eq!(w.state().board().flooded_count(), [0, 18, 37][index]);
        if phase == 2 {
            let late = pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["plot"] == 1315)
                .unwrap();
            let sample = late["Population"]
                .as_object()
                .unwrap()
                .keys()
                .map(|n| n.parse::<u32>().unwrap())
                .min()
                .unwrap();
            assert_eq!(sample, 211);
            w.set_turn(sample);
            let id = found(&mut w, 3, 1315);
            w.transfer_territory(id, PlotId::new(1231));
        }
    }
    let s = w.state();
    assert_eq!(s.board().flooded_count() as u32, pair["flooded"]);
    for row in rows {
        let q = PlotId::new(num(&row[0]));
        assert_eq!(s.board().is_flooded(q), row[2], "flood {q:?}");
        assert!(!s.board().is_submerged(q));
        assert_eq!(
            s.board().is_improvement_pillaged(q),
            pair["end"]["plots"][q.index()]["p"],
            "damage {q:?}"
        );
        if !row[5].is_null() {
            let city = s.cities().get(s.board().city_owner(q).unwrap()).unwrap();
            assert_eq!(city.plot, PlotId::new(num(&row[5])));
            assert_eq!(city.has_building(barrier), row[3]);
            if city.has_building(barrier) {
                assert_eq!(climate::coast::multiplier(s, city), 4);
            }
        }
    }
    let late = s.city_at_plot(PlotId::new(1315)).unwrap().0;
    assert!(
        economy::can_produce(
            r,
            s,
            late,
            ProductionItem::Building(c6_core::BuildingKind::Monument)
        )
        .is_err()
    );
}

// Reverse the plot registration order. A's second city also has two
// protected tiles, but earns no second point. B has its own first moment.
#[test]
fn mitigation_orders_cities_by_local_id_then_owner() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(20, 5, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
    }
    let b = PlayerId::new(1);
    let barrier = r
        .buildings
        .iter()
        .find(|d| d.blocks_coastal_flooding)
        .unwrap()
        .kind;
    for (player, q) in [(A, 42), (A, 48), (b, 56)] {
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            player,
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        );
        w.add_city_building(city, barrier);
    }
    for q in [49, 55, 47, 43] {
        w.set_lowland(PlotId::new(q), OneMeter);
    }
    w.set_lowland(PlotId::new(41), TwoMeters);
    w.set_turn(203);
    {
        let c = w.climate_mut();
        c.phase = 1;
        c.map_size = Some(MapSize::Standard);
    };
    climate::consume(&mut w, A, ResourceKind::Coal, 2000, climate::Usage::Power);
    for (phase, expected) in [
        (2, vec![(42, 1), (56, 1), (48, 0)]),
        (3, vec![(42, 0)]),
        (4, vec![]),
    ] {
        let mut events = vec![];
        climate::advance_events(&mut w);
        events.extend(w.runtime_mut().take_events());
        assert_eq!(events.pop(), Some(GameEvent::ClimatePhaseChanged { phase }));
        let reports: Vec<_> = events
            .iter()
            .map(|event| match event {
                GameEvent::CoastalFloodMitigated {
                    center, era_score, ..
                } => (center.index(), *era_score),
                _ => panic!("unexpected event {event:?}"),
            })
            .collect();
        assert_eq!(reports, expected);
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_settler_clears_marsh_before_annexation() {
    let pair = pair();
    let r = stock_rules();
    let seat = PlayerId::new(3);
    let site = PlotId::new(1315);
    let rice = r.resources.iter().find(|d| d.key == "rice").unwrap().kind;
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert_eq!(w.state().board().terrain(site), Terrain::Grassland);
    assert_eq!(w.state().board().feature(site), Feature::Marsh);
    for snapshot in ["start", "end"] {
        assert_eq!(pair[snapshot]["plots"][site.index()]["r"], "RESOURCE_RICE");
    }
    w.set_resource(site, rice);
    w.set_lowland(site, OneMeter);
    let observer = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    w.set_met(seat, observer);
    w.set_turn(194);
    let prior = crate::lifecycle::apply_found_city(
        &mut w,
        seat,
        UnitId::NONE,
        PlotId::new(1655),
        String::new(),
    );
    w.set_turn(203);
    climate::coast::apply(&mut w, 2);
    assert!(w.state().board().is_flooded(site));
    assert!(w.state().board().owner(site).is_none());
    // Ownership immediately before settlement isn't recorded. Supply both
    // branches with the same barbarian contact and the same starting Marsh.
    for owned in [false, true] {
        let mut trial = s.clone();
        let mut w = trial.world_mut(&mut context);
        if owned {
            w.transfer_territory(prior, site);
        }
        w.set_turn(211);
        let settler =
            crate::world::spawn_unit(&mut w, seat, c6_core::UnitKind::Settler, site, None);
        assert_eq!(
            crate::lifecycle::can_found_city(r, w.state(), seat, settler),
            Ok(site)
        );
        let before = w.state().climate().removed_features;
        let id = crate::lifecycle::apply_found_city(&mut w, seat, settler, site, String::new());
        assert_eq!(
            w.state().climate().removed_features - before,
            i32::from(owned)
        );
        assert_eq!(w.state().board().feature(site), Feature::None);
        assert_eq!(w.state().board().resource(site), Some(rice));
        assert_eq!(w.state().board().city_owner(site), Some(id));
        // Later submersion is a separate rule control beyond the save.
        climate::coast::apply(&mut w, 4);
        assert!(w.state().board().is_flooded(site));
        assert!(!w.state().board().is_submerged(site));
        let d = w.state().board().district(site).unwrap();
        assert!(w.state().districts().get(d).unwrap().completed);
    }
}

pub(super) fn restore_fuel(pair: &Value, c: &mut crate::state::climate::Climate) {
    let r = stock_rules();
    for row in pair["global_fuel"].as_array().unwrap() {
        let resource = [ResourceKind::Coal, ResourceKind::Oil, ResourceKind::Uranium]
            .into_iter()
            .find(|&k| row[1] == r.resource(k).key)
            .unwrap();
        c.account_mut(PlayerId::new(num(&row[0]))).fuels.push(Fuel {
            resource,
            total: Consumption {
                weighted_q8: num(&row[2]) as i32,
                raw_q8: num(&row[3]) as i32,
            },
            turn: Default::default(),
        });
    }
}
