use super::*;
use crate::state::{
    climate::{Deforestation, MapSize},
    disasters::Occurrence,
};
use crate::{Notice, climate, disasters};
use c6_core::{GovernmentKind, ImprovementKind};
use c6_core::{StockRng, Yields};
use c6_rules::disasters::{EVENTS, Severity, Source};

fn record(site: &Value, row: &Value) -> Occurrence {
    let river = site["river"].as_u64().map(|id| id as u32);
    let source = if river.is_some() {
        Source::River
    } else if site["active"].is_number() {
        Source::Volcano
    } else {
        Source::Eyjafjallajokull
    };
    let severity = [Severity::Minor, Severity::Major, Severity::Extreme][num(&row[1]) as usize];
    let mut e = Occurrence::new(
        num(&row[0]),
        source,
        severity,
        PlotId::new(num(&site["plots"][0])),
    );
    e.river = river;
    e.tiles_damaged = num(&row[2]);
    e.population_lost = num(&row[3]);
    e.units_lost = num(&row[4]);
    e.fertility_added = num(&row[5]) as i32;
    e
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_final_hazard_pool_and_world_history() {
    let d = pair();
    let r = stock_rules();
    let mut state = opening(&d, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    climate::warming(&mut w);
    let initial = w.state().climate().initial_removable.unwrap();
    let tail = &d["climate_tail"];
    assert_eq!(initial, tail[0]);
    w.add_player(Player::new(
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
    let mut cones = vec![];
    let mut history = vec![];
    for site in d["hazard_sites"].as_array().unwrap() {
        let plots: Vec<_> = site["plots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| PlotId::new(num(q)))
            .collect();
        if let Some(river) = site["river"].as_u64() {
            assert_eq!(site["named"], true);
            for p in plots {
                w.set_floodplain(p, river as u32, u8::MAX);
            }
        } else if let Some(turn) = site["active"].as_i64() {
            assert_eq!(
                w.state()
                    .board()
                    .geometry()
                    .neighborhood(plots[0], 1)
                    .collect::<Vec<_>>(),
                plots
            );
            cones.push((plots[0], site["named"].as_bool().unwrap(), turn as i32));
        }
        history.extend(
            site["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| record(site, row)),
        );
    }
    w.restore_xp2_volcanoes(&cones).unwrap();
    history.sort_by_key(|e| e.turn);
    assert_eq!(history.len(), 99);
    assert_eq!(
        history
            .iter()
            .filter(|e| e.turn > 192 && e.source == Source::Volcano)
            .count(),
        11
    );
    w.set_turn(221);
    {
        let c = w.climate_mut();
        c.disasters.history = history;
        for river in &mut c.disasters.rivers {
            river.named = true;
        }
        c.map_size = Some(MapSize::Standard);
        c.phase = 3;
        c.first_consumption = Some(num(&tail[1]));
        // Extreme's lower bound, no claim about the individual removals.
        c.removed_features = (initial * 40 + 99) / 100;
        c.deforestation_points = num(&tail[2]) as i32 - 5;
        coast::restore_fuel(&d, c);
        for seat in 0..8 {
            c.account_mut(PlayerId::new(seat)).current =
                num(&d["previous_footprints"][seat as usize]) as i32;
        }
    };
    w.resume_xp2_climate();
    // Sample without changing the restored activity or adding another event.
    *w.gameplay_rng() = StockRng::from_seed(33);
    let mut events = vec![];
    climate::advance(&mut w);
    events.extend(w.runtime_mut().take_notices());
    assert!(events.is_empty());
    let c = w.state().climate();
    assert_eq!(c.deforestation, Some(Deforestation::Extreme));
    assert_eq!(c.deforestation_points, tail[2]);
    assert_eq!(c.modifier_percent, tail[3]);
    assert_eq!(c.worst_change, d["changes"][0]);
    assert_eq!(c.average_change, d["changes"][1]);
    assert_eq!(c.next_ice_loss_turns.unwrap(), d["forecast"][0]);
    assert_eq!(c.next_sea_rise_turns.unwrap(), d["forecast"][1]);
    assert_eq!(c.total_co2(r, w.state().game_speed()), 4770);
    let odds = c.hazard_chances;
    let values = [
        odds.storm,
        odds.drought,
        odds.flood,
        odds.eruption,
        odds.storm_from_warming,
        odds.drought_from_warming,
        odds.flood_from_warming,
        0,
        odds.fire,
        odds.one_off,
        odds.fire_from_warming,
        0,
    ];
    assert_eq!(
        values.map(|v| u32::from(v) * 256),
        d["hazard_odds"]
            .as_array()
            .unwrap()
            .iter()
            .map(num)
            .collect::<Vec<_>>()
            .as_slice()
    );
    // Compare every date against the maximum modifier. The archive does
    // not contain the prior deforestation category for each individual date.
    let mut turns = vec![];
    for (i, v) in d["world_co2"].as_array().unwrap().iter().enumerate() {
        let adjusted = c.adjusted(i64::from(num(v)));
        if adjusted >= (2 + turns.len() as i32) * MapSize::Standard.co2_per_degree() / 2 {
            turns.push(i + 1);
        }
    }
    assert_eq!(serde_json::json!(turns), d["sea_events"]);
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_hampatu_mines_and_eruption_notices() {
    let d = pair();
    let r = stock_rules();
    let mut state = opening(&d, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    let cone = PlotId::new(3168);
    let site = d["hazard_sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["plots"][0] == 3168)
        .unwrap();
    let index = w
        .state()
        .climate()
        .disasters
        .volcanoes
        .iter()
        .position(|v| v.plot == cone)
        .unwrap();
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(3338),
        String::new(),
    );
    w.discover_hazards(cone);
    w.climate_mut().disasters.volcanoes[index].active_since = Some(num(&site["active"]));
    w.set_resource(PlotId::new(3085), c6_core::ResourceKind::Iron);
    let stone = r.resources.iter().find(|k| k.key == "stone").unwrap().kind;
    w.set_resource(PlotId::new(3252), stone);
    // One compatible roll sequence per event. Supply ownership of the
    // whole neighborhood by T186 and four intact Mines before T218.
    for (row, seed) in site["events"]
        .as_array()
        .unwrap()
        .iter()
        .zip([64, 78112, 41563])
    {
        let e = record(site, row);
        w.set_turn(e.turn);
        if e.turn == 186 {
            for q in site["plots"].as_array().unwrap() {
                w.transfer_territory(city, PlotId::new(num(q)));
            }
            w.edit_city(city, |c| c.population = 15);
            for q in [3169, 3085] {
                w.set_improvement(PlotId::new(q), ImprovementKind::Mine);
            }
        }
        if e.turn == 218 {
            w.edit_city(city, |c| c.population = 18);
            w.climate_mut().phase = 3;
            for q in [3169, 3085, 3253, 3252] {
                w.set_improvement(PlotId::new(q), ImprovementKind::Mine);
                w.set_improvement_pillaged(PlotId::new(q), false);
            }
        }
        if e.turn >= 186 {
            w.update_player_sight(A, |p, _, _| {
                p.discovered.insert(cone.index());
            });
        }
        let event = EVENTS
            .into_iter()
            .find(|v| v.source == e.source && v.severity == e.severity)
            .unwrap();
        let mut events = vec![];
        *w.gameplay_rng() = StockRng::from_seed(seed);
        assert_eq!(disasters::resolve_at(&mut w, event, index), e);
        events.extend(w.runtime_mut().take_notices());
        if e.turn >= 186 {
            assert_eq!(
                events,
                [Notice::EruptionNotice {
                    anchor: cone,
                    event: e
                }]
            );
            assert_eq!(crate::current_affected_cities(w.state()), [city]);
            let saved = d["cities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["plot"] == 3338)
                .unwrap();
            assert_eq!(
                w.state().cities().get(city).unwrap().population,
                saved["population"][e.turn.to_string()]
            );
        }
    }
    for (i, q) in [3085, 3169, 3252, 3253].into_iter().enumerate() {
        let plot = PlotId::new(q);
        let board = w.state().board();
        let y = |index: usize| num(&d["volcano_3168"][i][index]) as i32;
        assert_eq!(
            w.state().climate().disasters.fertility(plot),
            Yields::whole(y(0), y(1), 0, y(3), 0, 0)
        );
        assert_eq!(
            board.improvement(plot).is_some(),
            d["end"]["plots"][plot.index()]["im"].is_string()
        );
        if q != 3253 {
            assert_eq!(
                board.is_improvement_pillaged(plot),
                d["end"]["plots"][plot.index()]["p"]
            );
        }
    }
}

#[test]
fn eruption_notice_recipients_and_affected_city_footprints() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(14, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    let [a, b, dead, minor] = [
        PlayerKind::Major,
        PlayerKind::Major,
        PlayerKind::Major,
        PlayerKind::CityState,
    ]
    .map(|kind| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            112,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ))
    });
    let left = PlotId::new(62);
    let right = PlotId::new(63);
    let cone = PlotId::new(73);
    let see = |w: &mut WorldMut<'_>, owner, p: PlotId| {
        w.update_player_sight(owner, |v, _, _| {
            v.discovered.insert(p.index());
        })
    };
    for owner in [dead, minor] {
        see(&mut w, owner, left);
        see(&mut w, owner, cone);
    }
    w.set_alive(dead, false);
    see(&mut w, b, right);
    see(&mut w, a, cone);
    w.set_feature(cone, Feature::Volcano);
    w.discover_hazards(cone);
    let k = r
        .natural_wonders
        .iter()
        .position(|v| v.eruption == Some(Source::Eyjafjallajokull))
        .unwrap();
    for q in [left, right] {
        w.set_natural_wonder(q, NaturalWonderKind::new(k as u16));
        w.set_feature(q, Feature::Volcano);
    }
    for (turn, active) in [(3, true), (4, false)] {
        w.set_turn(turn);
        *w.gameplay_rng() = StockRng::from_seed(0);
        let mut events = vec![];
        disasters::advance(&mut w, true);
        events.extend(w.runtime_mut().take_notices());
        assert_eq!(
            events,
            [Notice::VolcanoActivityNotice { plot: cone, active }]
        );
    }
    let row = EVENTS
        .into_iter()
        .find(|e| e.source == Source::Eyjafjallajokull)
        .unwrap();
    for (turn, recipient, anchor) in [(5, b, right), (6, a, left)] {
        w.runtime_mut().collect_notices_for(recipient);
        w.set_turn(turn);
        if turn == 6 {
            see(&mut w, a, left);
        }
        let mut events = vec![];
        let event = disasters::resolve_at(&mut w, row, 1);
        events.extend(w.runtime_mut().take_notices());
        assert_eq!(event.plot, left);
        let summary = Occurrence {
            plot: anchor,
            current: anchor,
            ..event
        };
        assert_eq!(
            events,
            [Notice::EruptionNotice {
                anchor,
                event: summary
            }]
        );
    }
    let [first, second] = [(a, 44), (b, 53)].map(|(pid, q)| {
        crate::lifecycle::apply_found_city(&mut w, pid, UnitId::NONE, PlotId::new(q), String::new())
    });
    let north = w
        .state()
        .board()
        .geometry()
        .neighbor(left, Direction::NorthEast)
        .unwrap();
    let east = w
        .state()
        .board()
        .geometry()
        .neighbor(right, Direction::East)
        .unwrap();
    for (id, p) in [(first, north), (second, east)] {
        w.transfer_territory(id, p);
        w.set_feature(p, Feature::VolcanicSoil);
    }
    assert_eq!(crate::current_affected_cities(w.state()), [first, second]);
    w.set_feature(north, Feature::None);
    assert_eq!(crate::current_affected_cities(w.state()), [second]);
    w.transfer_territory(second, cone);
    w.set_turn(7);
    let row = EVENTS
        .into_iter()
        .find(|e| e.source == Source::Volcano)
        .unwrap();
    disasters::apply_at(&mut w, row, 0);
    assert_eq!(crate::current_affected_cities(w.state()), [second, first]);
}
