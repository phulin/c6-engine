//! XP2 event data checked independently by observations_226.py --data.
use super::*;
use crate::state::MomentKey;
use c6_core::{DistrictKind, UnitKind};
use c6_rules::Era;

fn score(s: &GameState) -> u32 {
    s.players().get(ACTOR).unwrap().ages.era_score
}

#[test]
fn gotm_226_structure_moment_indices() {
    let r = stock_rules();
    for (id, expected) in [
        (hub(), 29),
        (DistrictKind::Campus, 2),
        (DistrictKind::TheaterSquare, 8),
        (DistrictKind::IndustrialZone, 9),
        (DistrictKind::HolySite, 1),
    ] {
        assert_eq!(r.district(id).collection_index, expected);
    }
    for (name, expected) in [("military_academy", 28), ("stadium", 38)] {
        assert_eq!(
            r.buildings
                .iter()
                .find(|b| b.key == name)
                .unwrap()
                .collection_index,
            expected
        );
    }
    for (name, expected) in [
        ("petra", 54),
        ("taj_mahal", 96),
        ("kilwa_kisiwani", 92),
        ("great_lighthouse", 52),
        ("eiffel_tower", 72),
        ("estadio_do_maracana", 75),
    ] {
        assert_eq!(
            r.wonders
                .iter()
                .find(|b| b.key == name)
                .unwrap()
                .collection_index,
            expected
        );
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_niani_memphis_expiry() {
    let (pair, mut state, cities) = controlled_growth(54);
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let egypt = PlayerId::new(3);
    let home = cities[0];
    w.set_met(ACTOR, egypt);
    w.set_world_era(Era::Classical);
    w.player_mut(ACTOR).unwrap().set_trade_capacity(1);
    let memphis = crate::lifecycle::apply_found_city(
        &mut w,
        egypt,
        UnitId::NONE,
        PlotId::new(3575),
        String::new(),
    );
    // Route 137's surviving itinerary. Earlier itineraries are unknown.
    let path = [
        3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316, 3401, 3402, 3403, 3487, 3488, 3489, 3490,
        3575,
    ];
    let rates = &series(&pair, 0)["Gold"];
    assert_eq!(rates["54"], 11);
    assert_eq!(rates["55"], 20);
    assert_eq!(rates["66"], 61);
    assert_eq!(rates["67"], 61);
    let before = score(w.state());
    let initial = dispatch(&mut w, &path);
    for turn in 55..=83 {
        assert_eq!(trade::active_route_count(w.state(), ACTOR), 1);
        w.set_turn(turn);
        trade::settle_routes(&mut w, ACTOR);
    }
    assert_eq!(trade::active_route_count(w.state(), ACTOR), 0);
    assert_eq!(score(w.state()), before + 1);
    assert!(
        w.state()
            .history()
            .contains(&(ACTOR, MomentKey::ForeignPost(egypt)))
    );
    for city in [home, memphis] {
        assert!(
            w.state()
                .cities()
                .get(city)
                .unwrap()
                .trading_posts
                .contains(ACTOR.index())
        );
    }
    assert_eq!(
        trade::route_yields(r, w.state(), home, memphis).gold,
        initial.gold + 100
    );
    assert_eq!(rates["83"], 85);
    assert_eq!(rates["84"], 72);
    assert_eq!(rates["85"], 86);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_petra_tourism_and_theater() {
    let (pair, mut state, _) = through_t90();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = w.state().players().get(ACTOR).unwrap().capital;
    let tourism = &series(&pair, 0)["Tourism"];
    assert_eq!(pair["end"]["plots"][3143]["wonder_type"], "BUILDING_PETRA");
    let petra = r.wonders.iter().find(|d| d.collection_index == 54).unwrap();
    let plot = PlotId::new(3143);
    let theater = PlotId::new(3142);
    w.set_turn(108);
    w.player_mut(ACTOR).unwrap().set_era(Era::Medieval);
    let before = score(w.state());
    economy::complete_item(
        &mut w,
        home,
        ProductionItem::Wonder {
            kind: petra.kind,
            plot,
        },
    );
    assert_eq!(score(w.state()), before + 3);
    assert_eq!(tourism["108"], 0);
    for t in 109..=127 {
        if t == 124 {
            w.set_turn(123);
            let before = score(w.state());
            district(
                &pair,
                &mut w,
                home,
                3142,
                DistrictKind::TheaterSquare,
                "DISTRICT_THEATER",
            );
            assert_eq!(
                economy::district_adjacency_yields(
                    r,
                    w.state(),
                    DistrictKind::TheaterSquare,
                    theater
                )
                .culture,
                400
            );
            assert_eq!(score(w.state()), before + 3);
            w.player_mut(ACTOR).unwrap().set_era(Era::Renaissance);
        }
        let output =
            crate::progression::culture::city_tourism_per_turn(r, w.state(), home).unwrap();
        assert_eq!(tourism[t.to_string()], output, "T{t}");
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_niani_three_egyptian_routes() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut state = opening(&pair, Leader::MansaMusa);
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let egypt = PlayerId::new(3);
    w.set_met(ACTOR, egypt);
    w.set_world_era(Era::Classical);
    let mut found = |owner, n| {
        crate::lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        )
    };
    let home = found(ACTOR, 3059);
    let memphis = found(egypt, 3575);
    let akhetaten = found(egypt, 3649);
    let swenett = found(egypt, 3823);
    w.player_mut(ACTOR).unwrap().set_trade_capacity(1);
    let rates = &series(&pair, 0)["Gold"];
    let mem = [
        3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316, 3401, 3402, 3403, 3487, 3488, 3489, 3490,
        3575,
    ];
    let akh = [3059, 3143, 3144, 3229, 3230, 3314, 3399, 3482, 3566, 3649];
    let swe = [
        3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316, 3401, 3485, 3570, 3654, 3739, 3823,
    ];
    for t in 54..=116 {
        w.set_turn(t);
        if t == 89 {
            w.set_world_era(Era::Medieval);
        }
        trade::settle_routes(&mut w, ACTOR);
        match t {
            54 | 63 | 65 | 82 => {
                // Supply successive assignments of 6, 8 and 9 flat Desert tiles.
                for &n in match t {
                    54 => &[3141][..],
                    63 => &[3144, 3226],
                    82 => &[3227],
                    _ => &[],
                } {
                    assert_eq!(pair["end"]["plots"][n as usize]["oc"], 65536);
                    w.claim_plot_for_city(home, PlotId::new(n));
                }
                if t != 82 {
                    if t == 63 || t == 65 {
                        w.player_mut(ACTOR).unwrap().set_trade_capacity(if t == 63 {
                            2
                        } else {
                            3
                        });
                    }
                    let path = match t {
                        54 => &mem[..],
                        63 => &akh,
                        _ => &swe,
                    };
                    let income = dispatch(&mut w, path);
                    assert_eq!(income.gold, if t == 54 { 900 } else { 1100 });
                    assert_eq!(income.science, 0);
                }
            }
            84 | 99 => {
                // Price the next launch separately so the second trip cannot
                // change the measured expiry dates for the first three.
                let mut repeat = w.state().clone();
                let mut changes = crate::SimRuntime::setup();
                let mut branch = repeat.world_mut(&mut changes);
                let income = dispatch(&mut branch, if t == 84 { &mem[..] } else { &akh });
                assert_eq!(income.gold, 1300);
                if t == 99 {
                    // Second dispatch on this directed edge. The first
                    // launch date is a control, only the last one survives.
                    for turn in [100, 101] {
                        branch.set_turn(turn);
                        trade::settle_routes(&mut branch, ACTOR);
                    }
                    crate::lifecycle::ownership::rebel(
                        &mut branch,
                        akhetaten,
                        crate::diplomacy::loyalty::Rebellion::Free,
                    )
                    .unwrap();
                    let saved = serde_json::to_vec(branch.state()).unwrap();
                    let restored: GameState = serde_json::from_slice(&saved).unwrap();
                    assert!(restored.trade_itinerary(home, akhetaten).is_none());
                    let (record, path) = restored
                        .trade_history()
                        .find(|(h, _)| h.origin == home && h.destination == akhetaten)
                        .unwrap();
                    assert!(record.retired);
                    assert_eq!((record.sender, record.recipient), (ACTOR, egypt));
                    assert_eq!(
                        (record.starts, record.removals, record.started_turn),
                        (2, 2, 99)
                    );
                    assert_eq!((record.index, record.outward), (3, true));
                    assert_eq!(path, akh.map(PlotId::new));
                    assert_eq!(restored.units().get(record.trader).unwrap().plot, path[0]);
                }
                let mut amount = economy::IncomeQ8 {
                    gold: if t == 84 { 66 * 256 } else { 71 * 256 },
                    ..Default::default()
                };
                let mut old = amount;
                old.modify(Yields::ZERO, 10);
                assert_eq!(rates[t.to_string()], old.gold / 256);
                amount.gold += i64::from(income.gold) * 256 / 100;
                amount.modify(Yields::ZERO, 10);
                assert_eq!(rates[(t + 1).to_string()], amount.gold / 256);
            }
            83 | 98 | 116 => {
                let target = match t {
                    83 => memphis,
                    98 => akhetaten,
                    _ => swenett,
                };
                assert!(
                    w.state()
                        .cities()
                        .get(target)
                        .unwrap()
                        .trading_posts
                        .contains(ACTOR.index())
                );
                assert_eq!(
                    trade::active_route_count(w.state(), ACTOR),
                    match t {
                        83 => 2,
                        98 => 1,
                        _ => 0,
                    }
                );
            }
            _ => {}
        }
        // Hold the non-route base fixed separately within each interval.
        let base = match t {
            54 => 11,
            63..=66 => 23,
            82..=83 => 42,
            _ => continue,
        };
        let mut income = economy::IncomeQ8 {
            gold: base * 256 + i64::from(trade::city_income(r, w.state(), home).gold),
            ..Default::default()
        };
        income.modify(Yields::ZERO, if t == 54 { 0 } else { 10 });
        assert_eq!(rates[(t + 1).to_string()], income.gold / 256, "T{}", t + 1);
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_zanzibar_levy_and_ages() {
    use crate::{diplomacy::levy, progression::ages};
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut roster = 0;
    let center = |w: &mut WorldMut<'_>, owner, plot| {
        crate::lifecycle::apply_found_city(w, owner, UnitId::NONE, PlotId::new(plot), String::new())
    };
    // Supply the trait evidenced in both T243 maps, without claiming
    // an era of assignment or a particular random draw.
    let observers = [3, 5].map(PlayerId::new);
    for id in observers {
        w.player_mut(id)
            .unwrap()
            .set_opening_agenda(Some(c6_rules::OpeningAgenda::Sycophant));
    }
    // Supply centers for the age thresholds only. This includes acquired
    // cities and omits all rival rosters and intervening yield settlement.
    for (t, era, age, gained) in [
        (49, Era::Classical, Age::Normal, 0),
        (89, Era::Medieval, Age::Golden, 1),
        (129, Era::Renaissance, Age::Golden, 1),
        (169, Era::Industrial, Age::Dark, 0),
        (209, Era::Modern, Age::Heroic, 1),
    ] {
        let row = &pair["turns"][t - 1];
        let count = num(&row["cities"]) as usize;
        while roster < count {
            let entry = &pair["cities"][roster];
            let n = num(&entry["plot"]);
            if t == 129 && roster == 11 {
                w.set_turn(128);
                assert_eq!(n, 2224);
                assert_eq!(pair["end"]["plots"][2050]["saved_owner"], 10);
                let provider = envoy(&mut w, CityState::Zanzibar);
                center(&mut w, provider, 2050);
                w.add_envoys(ACTOR, provider, 2);
                // Supply a rival for the margin test, and a prior world
                // Horseman (seat 6 on T60). The levy roster is unknown.
                let rival = PlayerId::new(6);
                assert_eq!(pair["end"]["plots"][3450]["saved_owner"], 6);
                center(&mut w, rival, 3450);
                let key = MomentKey::StrategicUnit(c6_core::ResourceKind::Horses);
                w.remember_moment(rival, key);
                w.player_mut(ACTOR).unwrap().set_gold(100000);
                let start = num(&pair["turns"][127]["era"]);
                w.edit_age(ACTOR, |a| a.era_score = start);
                assert_eq!(
                    ages::thresholds(w.state().players().get(ACTOR).unwrap()).1,
                    89
                );
                spawn_unit(
                    &mut w,
                    provider,
                    UnitKind::Horseman,
                    PlotId::new(2050),
                    None,
                );
                let price = levy::prepare(r, w.state(), ACTOR, provider).unwrap();
                levy::apply(&mut w, ACTOR, provider, price);
                assert_eq!(score(w.state()), start + 1);
                assert!(!w.state().history().contains(&(ACTOR, key)));
                // No creation site or payment method is recorded.
                assert_eq!(r.unit(UnitKind::Horseman).collection_index, 34);
                let horse = spawn_unit(&mut w, ACTOR, UnitKind::Horseman, PlotId::new(3059), None);
                crate::progression::unit_created(&mut w, horse);
                assert_eq!(score(w.state()), start + 2);
                assert!(w.state().history().contains(&(ACTOR, key)));
            }
            center(&mut w, ACTOR, n);
            roster += 1;
        }
        if t == 129 {
            assert_eq!(score(w.state()), num(&row["era"]));
            assert!(
                w.state()
                    .history()
                    .contains(&(ACTOR, MomentKey::LargestByThreeCities))
            );
        } else {
            w.edit_age(ACTOR, |a| a.era_score = num(&row["era"]));
        }
        w.set_turn(t as u32);
        if t == 209 {
            // Both were friends by T95. Only test the evidenced Heroic transition.
            for id in observers {
                w.set_met(ACTOR, id);
            }
        }
        let before = trade::trade_capacity(r, w.state(), ACTOR);
        assert!(ages::advance(&mut w, era).contains(&(ACTOR, age)));
        assert_eq!(trade::trade_capacity(r, w.state(), ACTOR), before + gained);
        if t == 209 {
            use c6_rules::modifier::opinion::Opinion::*;
            for id in observers {
                assert_eq!(
                    [SycophantGolden, SycophantDark].map(|k| w
                        .state()
                        .diplomacy()
                        .opinion(id, ACTOR, k)
                        .value),
                    [6, 0]
                );
            }
        }
    }
}

#[test]
fn gotm_226_unit_moment_indices() {
    let r = stock_rules();
    for (key, index) in [
        ("galley", 26),
        ("mali_mandekalu_cavalry", 126),
        ("warrior", 21),
        ("musketman", 51),
        ("rock_band", 121),
        ("man_at_arms", 93),
        ("korean_hwacha", 106),
        ("biplane", 67),
    ] {
        let def = r.units.iter().find(|u| u.key == key).unwrap();
        assert_eq!(def.collection_index, index, "{key}");
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_tawdenni_expiry_and_cancellation() {
    let (pair, mut state, home) = through_t90();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_world_era(Era::Medieval);
    let destination = |s: &GameState, plot| s.city_at_plot(PlotId::new(plot)).unwrap().0;
    let vatican = destination(w.state(), 2212);
    let cahokia = destination(w.state(), 2900);
    let history = series(&pair, 1);
    for (turn, gold, faith) in [
        ("116", 84, 10),
        ("117", 70, 8),
        ("118", 86, 10),
        ("128", 115, 7),
        ("149", 101, 7),
        ("150", 134, 11),
    ] {
        assert_eq!(history["Gold"][turn], gold);
        assert_eq!(history["Faith"][turn], faith);
    }
    for turn in 90..=136 {
        w.set_turn(turn);
        if turn == 93 {
            merchants::activate(&pair, &mut w, "ibn_fadlan", 155);
        }
        if turn == 129 {
            w.set_world_era(Era::Renaissance);
        }
        trade::settle_routes(&mut w, ACTOR);
        let income = trade::city_trade_route_yields(r, w.state(), home);
        if turn >= 93 {
            assert_eq!(
                income.faith,
                match turn {
                    93..=126 => 500,
                    127..=135 => 200,
                    _ => 0,
                },
                "T{turn}"
            );
        }
        for (city, expiry) in [(vatican, 127), (cahokia, 136)] {
            assert_eq!(
                w.state()
                    .cities()
                    .get(city)
                    .unwrap()
                    .trading_posts
                    .contains(ACTOR.index()),
                turn >= expiry
            );
        }
        if turn == 116 {
            let mut branch = w.state().clone();
            let mut events = crate::SimRuntime::setup();
            let mut recalled = branch.world_mut(&mut events);
            let id = recalled
                .state()
                .trade_routes()
                .iter()
                .find(|(_, route)| route.destination == cahokia)
                .unwrap()
                .0;
            recalled.cancel_trade_route(id);
            let lost = income - trade::city_trade_route_yields(r, recalled.state(), home);
            assert_eq!((lost.gold, lost.faith), (1500, 200));
            assert!(
                !recalled
                    .state()
                    .cities()
                    .get(cahokia)
                    .unwrap()
                    .trading_posts
                    .contains(ACTOR.index())
            );
        }
    }
}
