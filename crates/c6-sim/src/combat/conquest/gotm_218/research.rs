//! Submission 771432 keeps research occurrences independently of delivery.
use super::*;
use crate::state::intelligence::{CitizenId, Contact, Gossip, Source};
use crate::{diplomacy::intelligence::gossip, progression};
use c6_core::TechKind;
use c6_rules::Era;

#[test]
#[ignore = "requires scripts/gotm/research_218.py output"]
fn gotm_218_research_in_personal_era_order() {
    let path = std::env::var("C6_GOTM_218_RESEARCH").unwrap();
    let rows: Vec<(u32, usize, String, Option<String>)> =
        serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    // Isolate the age filter with a qualified observer. Project each
    // major onto the same subject, updating its era in ledger order.
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [observer, subject] = [0, 1].map(PlayerId::new);
    w.set_met(observer, subject);
    w.intelligence_mut().record(
        observer,
        subject,
        Contact {
            since: 1,
            level: 3,
            source: Some(Source::Alliance),
            citizen: None,
        },
    );
    let mut eras = [Era::Ancient; 8];
    let mut earlier = [0; 2];
    let mut count = 0;
    for (turn, seat, name, new) in rows {
        let personal = eras[seat];
        if let Some(next) = new {
            let key = |e: Era| format!("ERA_{e:?}").to_uppercase();
            assert_eq!(key(personal), name);
            eras[seat] = [
                Era::Classical,
                Era::Medieval,
                Era::Renaissance,
                Era::Industrial,
                Era::Modern,
                Era::Atomic,
            ]
            .into_iter()
            .find(|&e| key(e) == next)
            .unwrap();
            continue;
        }
        let (prefix, id) = name.split_once('_').unwrap();
        let normalized = id.to_ascii_lowercase();
        let key = match normalized.as_str() {
            "games_recreation" => "games_and_recreation",
            "drama_poetry" => "drama_and_poetry",
            "the_wheel" => "wheel",
            k => k,
        };
        let (era, kind, index) = match prefix {
            "TECH" => {
                let d = r.techs.iter().find(|d| d.key == key).unwrap();
                (d.era, Gossip::Technology(d.kind), 0)
            }
            "CIVIC" => {
                let d = r.civics.iter().find(|d| d.key == key).unwrap();
                (d.era, Gossip::Civic(d.kind), 1)
            }
            _ => panic!("{name}"),
        };
        w.set_turn(turn);
        w.player_mut(subject).unwrap().era = personal;
        gossip::research(&mut w, subject, era, kind);
        count += 1;
        let pending = &w.state().intelligence().candidates;
        assert_eq!(pending.len(), count, "T{turn} seat {seat} {name}");
        assert_eq!(pending.last().unwrap().kind, kind);
        earlier[index] += usize::from(era < personal);
    }
    assert_eq!(count, 350);
    assert_eq!(earlier, [85, 34]);
}

#[test]
fn gotm_218_vietnam_research_during_secret_access() {
    let r = stock_rules();
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [observer, host] = [0, 1].map(PlayerId::new);
    w.set_met(observer, host);
    w.player_mut(host).unwrap().era = Era::Renaissance;
    let contact = Contact {
        since: 118,
        level: 3,
        source: Some(Source::Alliance),
        citizen: Some(CitizenId(27)),
    };
    w.intelligence_mut().record(observer, host, contact);
    let education = r.techs.iter().find(|t| t.key == "education").unwrap().kind;
    let humanism = r.civics.iter().find(|c| c.key == "humanism").unwrap().kind;
    // Supply only research occurrences. At equal priority the first
    // technology competes with the same-turn civic.
    for (turn, tech) in [
        (119, TechKind::Castles),
        (123, TechKind::Stirrups),
        (126, education),
    ] {
        w.set_turn(turn);
        progression::grant_technology(&mut w, host, tech);
        if turn == 119 {
            progression::grant_civic(&mut w, host, humanism);
            assert_eq!(w.state().intelligence().candidates.len(), 2);
        }
        gossip::select(&mut w);
        let report = w
            .state()
            .intelligence()
            .known_gossip(observer)
            .last()
            .unwrap();
        assert_eq!(
            (report.turn, report.kind, report.contact),
            (turn, Gossip::Technology(tech), contact)
        );
    }
    // A technology two eras behind and a prior-era construction stay silent.
    assert!(!gossip::current(
        r,
        w.state(),
        host,
        Some(TechKind::Castles),
        None
    ));
    progression::grant_technology(&mut w, host, TechKind::Mathematics);
    assert!(w.state().intelligence().candidates.is_empty());
}
