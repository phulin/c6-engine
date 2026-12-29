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
