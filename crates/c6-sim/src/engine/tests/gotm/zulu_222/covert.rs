//! XP2 mission histories and the independent Gossip::SpyData ledger.
use super::{
    wetlands::{found, read},
    *,
};
use c6_state::{
    espionage::{Assignment, Loot, Mission, NoticeKind, Outcome, Spy, Station},
    intelligence::{CitizenId, Contact, Gossip, Occurrence},
};

#[test]
#[ignore = "requires GOTM 222 pair and ratings with spy records"]
fn gotm_222_undetected_operations() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let (r, i) = stock_rules();
    let host = PlayerId::new(0);
    let observer = PlayerId::new(1);
    let mut state = opening(&pair, Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let capital = found(&mut w, 0, 1578);
    let second = found(&mut w, 0, 1510);
    for (city, kind, q) in [
        (capital, i.campus, 1651),
        (capital, i.commercial_hub, 1653),
        (second, i.commercial_hub, 1363),
    ] {
        let plot = PlotId::new(q);
        w.transfer_territory(city, plot);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District { kind, plot },
        );
    }
    // Supply a fully informed third party, including contact with each spy owner.
    w.set_met(observer, host);
    w.edit_intelligence(|intel| {
        intel.record(
            observer,
            host,
            Contact {
                since: 1,
                level: 4,
                source: None,
                citizen: None,
            },
        )
    });
    for row in ratings["actions"]["spies"].as_array().unwrap() {
        let turn = num(&row["turn"]);
        let actor = PlayerId::new(num(&row["owner"]));
        let citizen = Some(CitizenId(num(&row["citizen"]) as u8));
        let city = if row["city"] == 1578 { capital } else { second };
        w.set_turn(turn);
        w.set_met(actor, observer);
        let (mission, kind, loot, own, enemy) = match row["operation"].as_str().unwrap() {
            "STEAL_TECH_BOOST" => {
                // Supply this single eligible Eureka without guessing earlier grants.
                let tech = r
                    .techs
                    .iter()
                    .find(|t| u32::from(t.collection_index) == num(&row["loot"]))
                    .unwrap()
                    .kind;
                w.player_mut(host).unwrap().insert_tech(tech);
                (
                    Mission::StealTechBoost,
                    Some(Gossip::StealTechBoost),
                    Some(Loot::Boost(tech)),
                    NoticeKind::BoostAcquired { citizen, tech },
                    NoticeKind::BoostStolen(tech),
                )
            }
            "SIPHON_FUNDS" => {
                let amount = num(&row["loot"]) as i32;
                (
                    Mission::SiphonFunds,
                    Some(Gossip::SiphonFunds),
                    Some(Loot::Gold(amount)),
                    NoticeKind::FundsSiphoned { citizen, amount },
                    NoticeKind::FundsLost(amount),
                )
            }
            "NEUTRALIZE_GOVERNOR" => {
                // The history records the city but not which governor served there.
                w.assign_governor(host, Pingala, city);
                (
                    Mission::NeutralizeGovernor,
                    None,
                    None,
                    NoticeKind::GovernorDisplaced { citizen, turns: 7 },
                    NoticeKind::GovernorNeutralized {
                        governor: Pingala,
                        turns: 7,
                    },
                )
            }
            _ => unreachable!(),
        };
        let siphon = if let Some(Loot::Gold(n)) = loot { n } else { 0 };
        let before = w.state().players().get(actor).unwrap().gold;
        let records = w.state().intelligence().occurrences().len();
        // Each case supplies the pending operation, retained payout and a success
        // draw. The recorded level includes an earned promotion below the cap.
        w.edit_spies(actor, |spies| {
            *spies = vec![Some(Spy {
                citizen,
                rank: if turn == 209 { 3 } else { 0 },
                station: Some(Station {
                    city,
                    owner: host,
                    assignment: Some(Assignment {
                        mission,
                        completes: turn,
                        siphon,
                    }),
                }),
                ..Default::default()
            })]
        });
        *w.gameplay_rng() = (0..10000)
            .map(c6_core::StockRng::from_seed)
            .find(|&r| {
                let mut rng = r;
                rng.below(216) == 215
            })
            .unwrap();
        crate::espionage::check_operation(r, i, &mut w, actor, 0, &mut Vec::new());
        let s = w.state();
        let p = s.players().get(actor).unwrap();
        let target = s.players().get(host).unwrap();
        let history = p.espionage.missions().last().unwrap();
        assert_eq!(
            (history.initial, history.loot, history.city, history.turn),
            (Outcome::Success, loot, city, turn)
        );
        assert_eq!(history.plot, PlotId::new(num(&row["plot"])));
        assert_eq!(u32::from(history.level), num(&row["level"]));
        assert_eq!(p.espionage.notices().last().unwrap().kind, own);
        assert_eq!(target.espionage.notices().last().unwrap().kind, enemy);
        assert_eq!(p.gold - before, i64::from(siphon) * 100);
        if siphon > 0 {
            assert_eq!(s.cities().get(city).unwrap().siphoned_gold, siphon);
        }
        if mission == Mission::NeutralizeGovernor {
            assert_eq!(target.governor_at(city), None);
            assert_eq!(target.governors.neutralized[Pingala as usize], 7);
        }
        let items = &s.intelligence().occurrences()[records..];
        let private: Vec<_> = items
            .iter()
            .filter_map(|e| match e {
                Occurrence::Incident(event) if event.spy.is_some() => Some(event),
                _ => None,
            })
            .collect();
        assert_eq!(private.len(), usize::from(kind.is_some()));
        if let Some(kind) = kind {
            let event = private[0];
            assert_eq!(
                (event.kind, event.subject, event.other),
                (kind, host, Some(actor))
            );
            let site = event.spy.unwrap();
            assert_eq!(
                (site.city, site.ownership_generation, site.detected),
                (city, history.ownership_generation, false)
            );
            crate::diplomacy::intelligence::gossip::flush(&mut w);
            let report = w.state().intelligence().reports(observer).last().unwrap();
            assert_eq!(
                (report.kind, report.subject, report.other),
                (kind, Some(host), None)
            );
        }
    }
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with v14 identities"]
fn gotm_222_loyalty_and_theft_balances() {
    use crate::diplomacy::loyalty::{LoyaltyTrend, settle_city_loyalty};
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let cities = ratings["production"]["science"].as_object().unwrap();
    assert_eq!(cities.len(), 28);
    let mut losses = Vec::new();
    for (plot, v) in cities {
        let balance = num(&v["loyalty_q8"]) as i32;
        let delta = v["last_q8"].as_i64().unwrap() as i32;
        if plot == "2602" {
            // Disposition is still pending. Transfer has a forecast but this city
            // has never taken a loyalty step under its current owner.
            assert_eq!(
                (balance, delta, num(&v["trend"]), num(&v["trend_turns"])),
                (12800, 0, 2, 22)
            );
            continue;
        }
        let turns = num(&v["trend_turns"]);
        let trend = if v["trend"] == 1 {
            losses.push(plot.as_str());
            LoyaltyTrend::Losing { turns }
        } else {
            LoyaltyTrend::Gaining { turns }
        };
        assert_eq!(LoyaltyTrend::at_rate(balance, delta), trend, "{plot}");
    }
    assert_eq!(losses, ["1346"]);
    let (r, _) = stock_rules();
    let mut s = opening(&pair, Leader::Shaka);
    let mut log = DeltaLog::new();
    // Supply foreign pressure independently of the saved rate. Continuing
    // a loss after reload must not issue a fresh onset warning.
    let mut w = s.world_mut(&mut log);
    let city = found(&mut w, 0, 1346);
    let other = found(&mut w, 2, 1643);
    w.set_met(PlayerId::new(0), PlayerId::new(2));
    w.edit_city(other, |c| c.population = 2);
    let v = &cities["1346"];
    w.edit_city(city, |c| {
        c.set_loyalty_q8(num(&v["loyalty_q8"]) as i32);
        c.identity.last_change_q8 = v["last_q8"].as_i64().unwrap() as i32;
        c.identity.trend = LoyaltyTrend::Losing {
            turns: num(&v["trend_turns"]),
        };
    });
    let rt = SimRuntime::rebuild(&s);
    log.clear();
    assert!(!settle_city_loyalty(
        r,
        &mut s.world_mut(&mut log),
        &rt,
        city
    ));
    assert!(s.cities().get(city).unwrap().identity.trend.losing());
    assert!(
        !log.entries()
            .iter()
            .any(|d| matches!(d, c6_state::Delta::CityLosingLoyalty { .. }))
    );

    let treasury = &ratings["treasury"];
    assert_eq!(
        num(&treasury["excluding_deals"]) - num(&treasury["net"]),
        206 * 256
    );
    let mut w = s.world_mut(&mut log);
    for row in ratings["actions"]["spies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["operation"] == "SIPHON_FUNDS")
    {
        let plot = num(&row["city"]);
        let turn = num(&row["turn"]);
        let history = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["plot"] == plot && c["owner"] == 0)
            .unwrap();
        let gold = |t: u32| num(&history["Gold"][t.to_string()]);
        let peak = (turn - 7..turn).map(gold).max().unwrap();
        assert_eq!(num(&row["loot"]), (peak + 1) * 8);
        let target = found(&mut w, 0, plot);
        w.edit_city(target, |c| c.siphoned_gold = num(&row["loot"]) as i32);
        // Hold the T210 reading through the second tax before the Lab.
        // Earlier city samples are proxies, not dated tax receipts.
        for t in turn + 1..=211 {
            let mut output = economy::OpeningYields::default();
            output.income.gold = i64::from(gold(t.min(210))) * 256;
            economy::treasury::apply_siphon_losses(&mut w, &[(target, output)]);
        }
        assert_eq!(
            w.state().cities().get(target).unwrap().siphoned_gold as u32,
            num(&cities[&plot.to_string()]["siphoned"])
        );
    }
}

#[test]
#[ignore = "requires GOTM 222 pair"]
fn gotm_222_garrison_changes_the_warning_baseline_before_activation() {
    use crate::diplomacy::loyalty;
    let pair = read("C6_GOTM_222");
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let city = found(&mut w, 0, 1346);
    let source = found(&mut w, 2, 1643);
    let zulu = PlayerId::new(0);
    w.edit_city(source, |c| c.population = 2);
    w.set_met(zulu, PlayerId::new(2));
    // Supply a single garrison and two capitals four tiles apart. Neither
    // the submitted unit rank nor the actual pressure history is assumed.
    let unit = crate::world::spawn_unit(r, &mut w, zulu, i.warrior, PlotId::new(1346), None);
    let mut sim = crate::Simulator::from_snapshot(s);
    let losing = |s: &GameState| s.cities().get(city).unwrap().identity.trend.losing();
    for (q, decline) in [(1347, true), (1346, false), (1347, true)] {
        sim.state
            .world_mut(&mut sim.deltas)
            .move_unit(unit, PlotId::new(q));
        sim.resolve_arrivals();
        sim.runtime
            .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
        assert_eq!(losing(sim.state()), decline);
        assert_eq!(
            sim.state()
                .cities()
                .get(city)
                .unwrap()
                .identity
                .last_change_q8,
            0
        );
        sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    }
    let mut w = sim.state.world_mut(&mut sim.deltas);
    assert!(!loyalty::settle_city_loyalty(r, &mut w, &sim.runtime, city));
    let c = w.state().cities().get(city).unwrap();
    assert!(c.identity.last_change_q8 < 0 && !c.identity.loyalty_warning);
}
