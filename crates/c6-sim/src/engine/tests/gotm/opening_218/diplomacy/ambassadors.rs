//! Surviving Messenger attachments, travel and city-state recipients.
use super::*;
use crate::WorldMut;
use crate::{
    CaptureDisposition,
    diplomacy::{influence, loyalty},
    lifecycle::{self, ownership},
};
use c6_core::CityId;
use c6_rules::{CityState, GovernorKind::Amani};

fn evidence() -> Value {
    serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap()
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId, plot: u32) -> CityId {
    let (r, i) = stock_rules();
    lifecycle::apply_found_city(
        r,
        i,
        w,
        owner,
        UnitId::NONE,
        PlotId::new(plot),
        String::new(),
    )
}

fn post(w: &mut WorldMut<'_>, actor: PlayerId, city: CityId) {
    let (r, _) = stock_rules();
    w.set_met(actor, w.state().cities().get(city).unwrap().owner);
    w.player_mut(actor).unwrap().set_governor_titles(1);
    loyalty::assign_governor(r, w, actor, Amani, city);
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the restored Trade recipients"]
fn gotm_218_opening_zanzibar_keeps_the_visitor_through_the_senders_defeat() {
    let pair = evidence();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    add_minors(&mut w, 11);
    let [a, conqueror, sender, host] = [0, 2, 3, 11].map(PlayerId::new);
    w.player_mut(host)
        .unwrap()
        .set_city_state(Some(CityState::Zanzibar));
    found(&mut w, a, 3733);
    found(&mut w, conqueror, 2543);
    let last = found(&mut w, sender, 1882);
    let z = found(&mut w, host, 1978);
    // Isolate the stored posting. Supply a real token as a control
    // for the reset, without inferring the pre-defeat delegation.
    w.add_envoys(a, host, 4);
    w.add_envoys(sender, host, 1);
    post(&mut w, sender, z);
    for _ in 0..5 {
        influence::advance(r, &mut w, sender);
    }
    assert_eq!(w.state().effective_envoys(sender, host), 3);
    w.set_turn(127);
    ownership::transfer(r, &mut w, last, conqueror, 50);
    assert!(!w.state().players().get(sender).unwrap().alive);
    assert_eq!(w.state().suzerain(host), Some(a));
    let real = w.state().diplomacy().get(sender, host).envoys_sent;
    assert_eq!(
        serde_json::json!([
            real,
            w.state().effective_envoys(sender, host) - i32::from(real)
        ]),
        pair["zanzibar_delegation"]
    );
    // Probe the Lighthouse requirement with the same test building
    // before and after AllPlayers puts the revived major back.
    w.add_city_building(last, i.lighthouse);
    let gold = |s: &GameState| {
        economy::envoys::Schedule::new(r, s, sender)
            .yields(r, s.cities().get(last).unwrap(), None)
            .0
            .gold
    };
    assert_eq!(gold(w.state()), 0);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(135);
    w.set_active_player(a);
    w.set_met(a, sender);
    // Omit the intervening Free City occupation. Only the return to
    // the founder determines the restored effects tested here.
    ownership::transfer(r, &mut w, last, a, 50);
    ownership::resolve(r, &mut w, last, CaptureDisposition::Liberate);
    assert_eq!(w.state().players().get(sender).unwrap().capital, last);
    assert_eq!(
        w.state().players().get(sender).unwrap().ambassador(),
        Some((z, 1))
    );
    assert_eq!(
        pair["trade_recipients"]["zanzibar_small"],
        serde_json::json!([3])
    );
    // Transfer only copies buildings in live districts. Supply the
    // same test Lighthouse on the restored city as well.
    w.add_city_building(last, i.lighthouse);
    assert_eq!(gold(w.state()), 400);
    // A subsequent actual change of post ends the grant.
    loyalty::assign_governor(r, &mut w, sender, Amani, last);
    assert_eq!(gold(w.state()), 0);
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with Granada reports and travel records"]
fn gotm_218_opening_granada_declares_before_both_lead_reports() {
    let pair = evidence();
    let (r, _) = stock_rules();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    add_minors(&mut w, 14);
    let [a, four, five, six, host, sam, bol] = [0, 4, 5, 6, 8, 10, 14].map(PlayerId::new);
    for (id, kind) in [
        (host, CityState::Granada),
        (sam, CityState::Samarkand),
        (bol, CityState::Bologna),
    ] {
        w.player_mut(id).unwrap().set_city_state(Some(kind));
    }
    let city = found(&mut w, host, 3766);
    let old = found(&mut w, sam, 765);
    let new = found(&mut w, bol, 3408);
    // Enable the global ledger through the recorded contact with seat 4.
    w.set_turn(71);
    w.set_met(a, four);
    w.edit_intelligence(|intel| {
        intel.record(
            a,
            four,
            Contact {
                since: 71,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
    // A controlled two-token opening and a later real grant isolate
    // the two signals. The source of that grant is unknown.
    w.set_turn(127);
    w.set_active_player(a);
    for (sender, count) in [(a, 2), (four, 2), (five, 3), (six, 3)] {
        w.set_met(sender, host);
        w.add_envoys(sender, host, count);
    }
    for enemy in [four, six] {
        w.set_war(a, enemy, true);
    }
    post(&mut w, a, city);
    for turn in 128..132 {
        w.set_turn(turn);
        influence::advance(r, &mut w, a);
        assert_eq!(w.state().suzerain(host), None);
    }
    w.set_turn(132);
    influence::advance(r, &mut w, a);
    assert_eq!(w.state().suzerain(host), Some(a));
    assert_eq!(w.state().effective_envoys(a, host), 4);
    influence::grant(r, &mut w, a, host, 1);
    assert_eq!(w.state().effective_envoys(a, host), 5);
    let actual: Vec<_> = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|occ| {
            let Occurrence::Incident(item) = occ else {
                return None;
            };
            matches!(item.kind, Gossip::DeclaredWar | Gossip::Influence)
                .then(|| [item.subject.index(), item.other.unwrap().index()])
        })
        .collect();
    assert_eq!(serde_json::json!(actual), pair["granada_reports"]);
    // Seat 5's two retained site clocks give a separate travel check.
    post(&mut w, five, old);
    for _ in 0..5 {
        influence::advance(r, &mut w, five);
    }
    assert_eq!(w.state().effective_envoys(five, sam), 2);
    w.set_met(five, bol);
    loyalty::assign_governor(r, &mut w, five, Amani, new);
    influence::advance(r, &mut w, five);
    for (index, (minor, city)) in [(sam, old), (bol, new)].into_iter().enumerate() {
        let p = w.state().players().get(five).unwrap();
        let elapsed = 5 - p.governor_turns_remaining(Amani, city);
        assert_eq!(
            serde_json::json!([131072 + minor.index(), 65536, elapsed]),
            pair["travelling_ambassador"][index]
        );
        assert_eq!(w.state().effective_envoys(five, minor), 0);
    }
}
