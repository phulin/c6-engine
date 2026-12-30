use super::*;
use crate::GameEvent;
use c6_core::ImprovementKind;
use c6_core::StockRng;
use c6_rules::disasters::{EVENTS, Event};

fn flood(severity: Severity) -> Event {
    EVENTS
        .into_iter()
        .find(|e| e.source == Source::River && e.severity == severity)
        .unwrap()
}

#[test]
fn avoidance_announces_only_the_first_saved_bank_and_skips_damage_draws() {
    let r = stock_rules();
    let (mut state, actor, _) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let other = w.add_player(Player::new(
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
    w.player_mut(actor)
        .unwrap()
        .set_leader(Some(Leader::Cleopatra));
    let [a, b] = [39, 41].map(PlotId::new);
    for (player, p) in [(actor, a), (other, b)] {
        w.set_floodplain(p, 2, 0);
        w.set_feature(p, Feature::Floodplains);
        w.set_improvement(p, ImprovementKind::Farm);
        w.update_player_sight(player, |v, _, _| {
            v.discovered.insert(p.index());
        });
    }
    let mut events = Vec::new();
    *w.gameplay_rng() = StockRng::from_seed(7);
    let e = crate::disasters::resolve_at(&mut w, flood(Severity::Major), 0);
    events.extend(w.runtime_mut().take_events());
    assert!(!e.mitigated);
    assert_eq!(w.state().rng().gameplay.call_count(), 12);
    assert_eq!(
        events,
        [
            GameEvent::FloodAvoided {
                recipient: actor,
                plot: a,
                owner: actor,
                severity: Severity::Major
            },
            GameEvent::FloodNotice {
                recipient: actor,
                event: e,
                prevention: None
            },
            GameEvent::FloodNotice {
                recipient: other,
                event: e,
                prevention: None
            }
        ]
    );
}

#[test]
fn pillaged_bath_stops_protecting_and_repair_restores_registry_order_faith() {
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [bath, field] = [39, 41].map(PlotId::new);
    let kind = r.wonders.iter().find(|v| v.prevents_floods).unwrap().kind;
    w.set_river(field, Direction::East);
    w.set_floodplain(field, 8, 0);
    w.add_floodplain_edge(field, 3, Direction::East.bit());
    w.set_floodplain(bath, 3, 0);
    w.set_feature(field, Feature::Floodplains);
    w.set_feature(bath, Feature::Floodplains);
    w.set_improvement(field, ImprovementKind::Farm);
    w.complete_wonder(kind, city, bath);
    w.set_wonder_pillaged(bath, true);
    let run = |w: &mut WorldMut<'_>| crate::disasters::apply_at(w, flood(Severity::Minor), 0);
    assert!(!run(&mut w).mitigated);
    assert!(w.state().board().is_improvement_pillaged(field));
    let faith = |s: &GameState| economy::plot_yields(r, s, field, Some(actor)).faith;
    assert_eq!(faith(w.state()), 0);
    w.set_wonder_pillaged(bath, false);
    assert_eq!(faith(w.state()), 100);
    assert!(run(&mut w).mitigated);
    assert_eq!(faith(w.state()), 200);
}

#[test]
#[ignore = "requires the prepared 228 pair with river histories"]
fn gotm_228_lena_protection_and_wadi_population() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let climate = &d["climate"];
    let history = climate["events"].as_array().unwrap();
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let lena = PlayerId::new(4);
    let wadi = PlayerId::new(1);
    for (index, start) in [1422, 3441].into_iter().enumerate() {
        for bank in climate["banks"][start.to_string()].as_array().unwrap() {
            w.set_floodplain(PlotId::new(num(bank)), index as u32, 0);
        }
    }
    // The population series for city UID 28 drops 10 to 9 on turn 91.
    // Supply only this center and its first ring.
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        wadi,
        UnitId::NONE,
        PlotId::new(3357),
        String::new(),
    );
    w.edit_city(city, |c| c.population = 10);
    let row = history
        .iter()
        .find(|e| e["turn"] == 91 && e["plot"] == 3441)
        .unwrap();
    let event = flood(Severity::Extreme);
    w.set_turn(91);
    // Choose a stream hitting the second bank on the population row.
    *w.gameplay_rng() = (1..1000)
        .map(StockRng::from_seed)
        .find(|&rng| {
            let mut x = rng;
            for _ in 0..25 {
                x.below(100);
            }
            x.below(100) < event.casualties
        })
        .unwrap();
    let mut events = Vec::new();
    w.update_player_sight(wadi, |v, _, _| {
        v.discovered.insert(3356);
    });
    let hit = crate::disasters::resolve_at(&mut w, event, 1);
    events.extend(w.runtime_mut().take_events());
    assert_eq!(hit.population_lost, row["pop"]);
    assert_eq!(w.state().cities().get(city).unwrap().population, 9);
    assert!(events.contains(&GameEvent::FloodNotice {
        recipient: wadi,
        event: hit,
        prevention: None
    }));
    let center = PlotId::new(1339);
    let bath = PlotId::new(1255);
    let city =
        crate::lifecycle::apply_found_city(&mut w, lena, UnitId::NONE, center, String::new());
    w.set_turn(108);
    w.complete_wonder(
        r.wonders.iter().find(|v| v.prevents_floods).unwrap().kind,
        city,
        bath,
    );
    w.update_player_sight(lena, |v, _, _| {
        v.discovered.insert(1339);
    });
    for (turn, severity, faith) in [(156, Severity::Major, 100), (190, Severity::Extreme, 200)] {
        let row = history
            .iter()
            .find(|e| e["turn"] == turn && e["plot"] == 1422)
            .unwrap();
        w.set_turn(turn);
        // Five plains banks. First four yield rows check other terrain.
        let [food, production] = c6_rules::disasters::FLOOD_YIELDS[severity.index()][2];
        *w.gameplay_rng() = (1..10000)
            .map(StockRng::from_seed)
            .find(|&rng| {
                let mut x = rng;
                for _ in 0..20 {
                    x.below(100);
                }
                (0..10)
                    .filter(|&i| x.below(100) < (if i < 5 { food } else { production }) / 2)
                    .count() as u32
                    == num(&row["gains"])
            })
            .unwrap();
        events.clear();
        let e = crate::disasters::resolve_at(&mut w, flood(severity), 0);
        events.extend(w.runtime_mut().take_events());
        assert_eq!(e.mitigated, row["protected"]);
        assert_eq!(e.fertility_added, row["gains"]);
        assert_eq!(e.tiles_damaged, row["tiles"]);
        assert_eq!(e.population_lost, row["pop"]);
        assert_eq!(w.state().rng().gameplay.call_count(), 30);
        assert!(events.contains(&GameEvent::FloodNotice {
            recipient: lena,
            event: e,
            prevention: Some(bath)
        }));
        assert_eq!(
            economy::plot_yields(r, w.state(), center, Some(lena)).faith,
            faith
        );
    }
}
