//! Use the recorded city subtotals at the boundary between local Tourism
//! and international influence. Earlier bilateral modifiers are unknown.
use super::*;
use crate::lifecycle;
use c6_core::{PlotId, UnitId};
use c6_state::DeltaLog;

pub(crate) fn submission(r: &CompiledRules, mut s: GameState, pair: &serde_json::Value) {
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let id = |i| PlayerId::new(i as u32);
    let actor = id(0);
    w.set_turn(147);
    let mut cities = Vec::new();
    for row in pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["owner"] == 0 && !c["Population"]["147"].is_null())
    {
        let plot = PlotId::new(row["plot"].as_u64().unwrap() as u32);
        let city = w.state().board().city_owner(plot).unwrap_or_else(|| {
            lifecycle::apply_found_city(
                r,
                c6_rules::stock_rules().1,
                &mut w,
                actor,
                UnitId::NONE,
                plot,
                String::new(),
            )
        });
        let secular = row["Tourism"]["147"].as_i64().unwrap() as i32;
        cities.push((city, secular));
    }
    assert_eq!(cities.len(), 27);
    assert_eq!(cities.iter().map(|(_, n)| n).sum::<i32>(), 305);
    let ids = c6_rules::stock_rules().1;
    // Active major edges and one-way grants verified by faith_218.py.
    // Only endpoints matter here. Ignore inactive edges and do not infer
    // the paths that were available when each Trader was dispatched.
    for (i, government) in [
        ids.merchant_republic,
        ids.monarchy,
        ids.oligarchy,
        ids.autocracy,
        ids.monarchy,
        ids.autocracy,
        ids.oligarchy,
        ids.autocracy,
    ]
    .into_iter()
    .enumerate()
    {
        w.player_mut(id(i)).unwrap().set_government(government);
    }
    for i in [7, 5, 1, 3] {
        w.set_open_borders(id(i), actor, true);
    }
    for (turn, from, partner, to) in [
        (129, 893, 7, 906),
        (135, 3096, 5, 2601),
        (136, 3733, 1, 1641),
        (137, 3824, 3, 2332),
        (138, 893, 7, 825),
        (143, 3824, 3, 1882),
        (145, 3350, 5, 2436),
    ] {
        assert_eq!(pair["end"]["plots"][to as usize]["saved_owner"], partner);
        let origin = w.state().city_at_plot(PlotId::new(from)).unwrap().0;
        let destination = lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            id(partner),
            UnitId::NONE,
            PlotId::new(to),
            String::new(),
        );
        w.add_trade_route(c6_state::TradeRoute {
            owner: actor,
            origin,
            destination,
            trader_unit: UnitId::NONE,
            path: Vec::new(),
            started_turn: turn,
            turns_remaining: 0,
        });
    }
    assert_eq!(
        crate::economy::luxuries::monopolies::bonus(
            r,
            w.state(),
            w.state().players().get(actor).unwrap()
        )
        .gold,
        100
    );
    let computers = ids.computers;
    w.player_mut(actor).unwrap().insert_tech(computers);
    let sampled = |s: &GameState| {
        let p = s.players().get(actor).unwrap();
        let mut out = output(r, s, p, false);
        assert_eq!(out.monopoly_percent, 231);
        let pct = 100 + bonus(r, s, actor, Channel::TourismPercent);
        assert_eq!(pct, 125);
        out.cities = cities
            .iter()
            .map(|&(id, base)| CityTourism {
                id,
                secular: base * pct / 100,
                religious: 0,
                enhanced: None,
            })
            .collect();
        assert_eq!(out.cities.iter().map(|c| c.secular).sum::<i32>(), 372);
        out
    };
    // The submitted seat 7 is the only other destination with visitors.
    // Initialize seats from the lifetime Culture and pressure ledgers,
    // subtracting one controlled turn of Indonesian pressure.
    let totals = [
        0i64, 4703198, 4602231, 3881529, 4332603, 4770270, 4298910, 4779244,
    ];
    let gains = [0, 362833, 315217, 362833, 315217, 362833, 315217, 362833];
    let lifetime = [
        4752976i64, 964629, 1990698, 786263, 983951, 1042272, 1652894, 1767360,
    ];
    for i in 0..8 {
        w.player_mut(id(i))
            .unwrap()
            .set_lifetime_culture_precise(lifetime[i] * 25);
        if i != 0 {
            w.set_met(actor, id(i));
        }
        if i != 7 {
            w.set_met(id(7), id(i));
        }
    }
    for (i, pressure) in [668810, 764387, 667808, 584795, 854577, 1156765, 768623]
        .into_iter()
        .enumerate()
    {
        credit(&mut w, id(7), id(i), pressure);
    }
    for i in 1..8 {
        credit(&mut w, actor, id(i), totals[i] - gains[i]);
    }
    assert_eq!(visiting_tourists(w.state(), actor), 66);
    assert_eq!(domestic_tourists(w.state(), id(2)), 66);
    assert!(lifecycle::activation_victory(r, w.state(), actor).is_none());
    let mut forecast = Forecast::default();
    let out = sampled(w.state());
    apply_output(r, &mut w, actor, out, Some(&mut forecast));
    assert_eq!(forecast.international.len(), 7);
    assert_eq!(visiting_tourists(w.state(), actor), 66);
    assert_eq!(domestic_tourists(w.state(), id(2)), 66);
    let out = sampled(w.state());
    apply_output(r, &mut w, actor, out, None);
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    for row in forecast.international {
        let i = row.source.index();
        let flow = p.tourism.from[i];
        assert_eq!(row.gain_q8, gains[i]);
        assert_eq!(
            p.cumulative_tourism[i] * 256 + i64::from(flow.fraction_q8),
            totals[i]
        );
        assert_eq!(row.visitors, flow.visitors);
        assert_eq!(row.visitors, [0, 11, 11, 9, 10, 11, 10, 11][i]);
        assert!(row.dominant && p.tourism.dominant_over.contains(i));
    }
    assert_eq!(visiting_tourists(s, actor), 73);
    for (i, n) in [184, 25, 65, 20, 26, 27, 53, 58].into_iter().enumerate() {
        assert_eq!(domestic_tourists(s, id(i)), n);
    }
    assert!(s.victory().is_none());
    let victory = lifecycle::activation_victory(r, s, id(1)).unwrap();
    assert_eq!(
        (victory.kind, victory.winner, victory.turn),
        (VictoryKind::Culture, actor, 147)
    );
}
