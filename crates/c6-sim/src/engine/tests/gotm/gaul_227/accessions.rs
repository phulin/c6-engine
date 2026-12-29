use super::*;
use crate::CaptureDisposition;
use crate::diplomacy::loyalty::{self, LoyaltyTrend, Rebellion};
use crate::lifecycle::{free_cities, ownership};
use c6_core::CityId;
use c6_rules::Difficulty;

fn center(w: &mut WorldMut<'_>, seat: u32, plot: u32) -> CityId {
    let (r, i) = stock_rules();
    crate::lifecycle::apply_found_city(
        r,
        i,
        w,
        PlayerId::new(seat),
        UnitId::NONE,
        PlotId::new(plot),
        String::new(),
    )
}

fn capitals(pair: &Value) -> GameState {
    let mut s = opening(pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for c in pair["city_entities"].as_array().unwrap() {
        if c["id"] == 65536 && num(&c["owner"]) < 8 {
            center(&mut w, num(&c["owner"]), num(&c["plot"]));
        }
    }
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    s
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_claimants_across_accessions() {
    let pair = pair();
    let (r, _) = stock_rules();
    let mut s = capitals(&pair);
    let mut log = DeltaLog::new();
    let mut site = None;
    for (index, (plot, old, next)) in [
        (2308, 1, 4),
        (2308, 4, 1),
        (2675, 3, 0),
        (1958, 5, 1),
        (2308, 1, 4),
    ]
    .into_iter()
    .enumerate()
    {
        let record = &pair["independent_cities"][index];
        assert_eq!(*record, serde_json::json!([plot, 0, 4, 0]));
        let saved = &pair["closing_claimants"][plot.to_string()];
        let mut w = s.world_mut(&mut log);
        let city = if plot == 2308 {
            *site.get_or_insert_with(|| center(&mut w, old, plot))
        } else {
            center(&mut w, old, plot)
        };
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.original_owner, PlayerId::new(num(&saved["founder"])));
        assert_eq!(c.owner, PlayerId::new(old));
        let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.identity.independent.as_ref().unwrap().turns_since_unit, 0);
        assert_eq!(c.identity.inherited_urban_defenses, 0);
        // Isolate the final disposition. The earlier intervals give no
        // individual balances, so supply the ledger only at the last one.
        let last = index >= 2;
        let mut claims = Vec::new();
        if last {
            assert_eq!(saved["owner"], next);
            for row in saved["claims"].as_array().unwrap() {
                claims.push((PlayerId::new(num(&row[0])), i64::from(num(&row[1]))));
            }
        }
        let recipient = PlayerId::new(next);
        if next != 0 {
            w.player_mut(recipient)
                .unwrap()
                .set_computer_difficulty(Some(Difficulty::Deity));
            if last {
                assert_eq!(claims.len(), 3);
                assert_eq!(claims.iter().max_by_key(|v| v.1).unwrap().0, recipient);
            }
        }
        w.edit_city(city, |c| c.identity.accumulated = claims.clone());
        w.set_active_player(free);
        ownership::rebel(r, &mut w, city, Rebellion::Join(recipient)).unwrap();
        w.set_active_player(recipient);
        ownership::queue_accession(&mut w, recipient);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        assert_eq!(sim.state().pending_capture().unwrap().city, city);
        assert!(sim.validate(recipient, &Command::EndTurn).is_err());
        let report = sim.execute(recipient, Command::ForceEndTurn).unwrap();
        assert_eq!(report.events.iter().any(|e|matches!(e,GameEvent::CaptureResolved{city:id,disposition:CaptureDisposition::Keep,..} if *id==city)),next==0);
        s = sim.snapshot();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.owner, recipient);
        assert!(c.identity.rebelled_from.is_none() && c.identity.independent.is_none());
        assert_eq!(c.identity.accumulated, claims);
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_five_free_city_activations() {
    let pair = pair();
    let saved = &pair["closing_claimants"]["2181"];
    let (r, i) = stock_rules();
    let mut state = capitals(&pair);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = center(&mut w, 7, 2181);
    w.edit_city(city, |c| c.population = 2);
    economy::create_building(r, &mut w, city, i.monument);
    w.player_mut(PlayerId::new(7))
        .unwrap()
        .insert_tech(r.urban_defenses.unwrap().0);
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    assert_eq!(saved["owner"], 62);
    assert_eq!(saved["founder"], 7);
    assert_eq!(saved["population"], 2);
    // Use pressure multipliers consistent with the closing identity totals.
    for (seat, age) in [(0, Age::Golden), (2, Age::Dark), (7, Age::Dark)] {
        w.edit_age(PlayerId::new(seat), |a| a.age = age);
    }
    for turn in 216..=220 {
        w.set_turn(turn);
        for plot in [2176, 1937, 1850, 2691, 2514, 2851, 2518] {
            let source = pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["plot"] == plot)
                .unwrap();
            let Some(pop) = source["Population"][(turn + 1).to_string()].as_u64() else {
                continue;
            };
            let id = match w.state().city_at_plot(PlotId::new(plot)) {
                Some((id, _)) => id,
                None => center(&mut w, num(&source["owner"]), plot),
            };
            w.edit_city(id, |c| c.population = pop as u16);
        }
        let rt = SimRuntime::rebuild(w.state());
        assert!(!loyalty::settle_city_loyalty(r, &mut w, &rt, city));
        free_cities::activate(r, &mut w, &rt, free);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            c.identity.independent.as_ref().unwrap().turns_since_unit,
            ((turn - 215) % 5) as u8
        );
    }
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.owner, free);
    assert_eq!(c.original_owner, PlayerId::new(7));
    assert_eq!(
        pair["independent_cities"][5],
        serde_json::json!([2181, 1, 0, c.identity.inherited_urban_defenses])
    );
    assert_eq!(c.outer_max_hp, 400);
    assert_eq!(saved["loyalty"], c.loyalty_q8());
    assert_eq!(saved["change"], c.identity.last_change_q8);
    assert_eq!(saved["outcome"], 1);
    assert_eq!(saved["turns"], 7);
    assert_eq!(c.identity.trend, LoyaltyTrend::Losing { turns: 7 });
    assert_eq!(c.identity.accumulated.len(), 3);
    for row in saved["claims"].as_array().unwrap() {
        assert!(
            c.identity
                .accumulated
                .contains(&(PlayerId::new(num(&row[0])), i64::from(num(&row[1])))),
            "{row:?} {:?}",
            c.identity.accumulated
        );
    }
}
