//! Final location and visitor counters checked by observations_226.py.
use super::*;
use crate::{
    GameEvent,
    progression::{culture::*, parks},
};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_resort_rates_and_dominance() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let capital = shows::found(&mut w, actor, 3059);
    let eiffel = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 72)
        .unwrap()
        .kind;
    w.complete_wonder(eiffel, capital, PlotId::new(3060));
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(c6_core::TechKind::Computers);
    p.insert_civic(
        r.civics
            .iter()
            .find(|d| d.key == "environmentalism")
            .unwrap()
            .kind,
    );
    // Isolate both resorts in each portrait city. The samples alone
    // cannot date construction, especially at 2637 (only 9 lifetime).
    for (center, sites) in [
        (2712, [2797, 2630]),
        (2550, [2633, 2635]),
        (2387, [2556, 2637]),
    ] {
        let city = shows::found(&mut w, actor, center);
        let row = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["plot"] == center && v["Tourism"]["243"].is_number())
            .unwrap();
        for (n, site) in sites.into_iter().enumerate() {
            let q = PlotId::new(site);
            let saved = &pair["end"]["plots"][site as usize];
            assert_eq!(saved["im"], "IMPROVEMENT_SKI_RESORT");
            assert_eq!(saved["saved_appeal"], 6);
            w.transfer_territory(city, q);
            let before = city_tourism_per_turn(r, w.state(), city).unwrap();
            w.set_improvement(q, c6_core::ImprovementKind::SkiResort);
            assert_eq!(parks::appeal(r, w.state(), q), 6);
            let gain = city_tourism_per_turn(r, w.state(), city).unwrap() - before;
            assert_eq!(gain, 9);
            let rate = |t: usize| num(&row["Tourism"][t.to_string()]);
            assert_eq!(rate(241 + n) - rate(240 + n), gain as u32);
        }
    }

    // Re-evaluate the submitted balances without adding another turn of
    // Tourism. Supply the source departures unrelated to Mali and an
    // empty previous dominance mask to exercise all transition reports.
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut w = s.world_mut(&mut context);
    w.set_turn(243);
    let totals = [
        0i64, 39088305, 22331440, 20482366, 22147696, 20381298, 20208560, 20249636,
    ];
    let domestic = [597, 305, 116, 208, 94, 288, 387, 164];
    let visitors = [0, 95, 54, 50, 54, 49, 49, 49];
    let lifetime = [
        17951421i64,
        10522368,
        4872665,
        7039799,
        4367994,
        9175883,
        11842319,
        6063457,
    ];
    let mut expected = vec![];
    for seat in 1..8 {
        let rival = PlayerId::new(seat as u32);
        w.set_met(actor, rival);
        let mut p = w.player_mut(rival).unwrap();
        p.set_lifetime_culture_precise(lifetime[seat] * 25);
        p.tourism_mut().departed =
            (lifetime[seat] / 25600) as i32 - domestic[seat] - visitors[seat];
        let mut p = w.player_mut(actor).unwrap();
        p.cumulative_tourism_mut()[seat] = totals[seat] / 256;
        p.tourism_mut().from.resize(8, Default::default());
        p.tourism_mut().from[seat].fraction_q8 = totals[seat] as u8;
        for recipient in [actor, rival] {
            expected.push(GameEvent::CulturalDominanceNotice {
                recipient,
                dominant: actor,
                rival,
            });
        }
    }
    expected.extend((0..8).map(|i| GameEvent::CultureVictorySoon {
        recipient: PlayerId::new(i),
        contender: actor,
        turns: 0,
    }));
    let mut events = vec![];
    settle_with_notices(&mut w, actor);
    events.extend(w.runtime_mut().take_events());
    assert_eq!(events, expected);
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    assert_eq!(p.tourism.last_visitors, 400);
    for seat in 1..8 {
        assert_eq!(
            domestic_tourists(s, PlayerId::new(seat as u32)),
            i64::from(domestic[seat])
        );
        assert_eq!(p.tourism.from[seat].visitors, visitors[seat]);
        assert_eq!(p.tourism.from[seat].turns_until_dominant, Some(0));
    }
    assert_eq!(evaluate_culture_victory(s).unwrap().winner, actor);
    events.clear();
    settle_with_notices(&mut w, actor);
    events.extend(w.runtime_mut().take_events());
    assert_eq!(events, expected[14..]);
}
