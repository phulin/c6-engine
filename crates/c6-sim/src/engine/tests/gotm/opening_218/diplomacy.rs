//! Enactment references and Indonesia's first two declarations.
use super::*;
use crate::diplomacy::{apply_send_envoy, deals, war};
use c6_state::{
    diplomacy::{Deal, Terms, WarCause},
    intelligence::{Contact, Gossip, Occurrence},
};

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the diplomatic ledger"]
fn gotm_218_opening_bologna_and_the_first_two_wars() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pair["early_gold_items"],
        serde_json::json!([
            [1002, 4, 48, 0, 1],
            [1003, 4, 51, 0, 1],
            [1004, 7, 63, 0, 5],
            [1005, 3, 63, 0, 5],
            [1009, 4, 64, 0, 5],
            [1011, 3, 66, 0, 5]
        ])
    );
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [a, b, c, m, n, bol] = [0, 1, 3, 11, 12, 14].map(PlayerId::new);
    add_minors(&mut w, 14);
    w.player_mut(bol)
        .unwrap()
        .set_city_state(Some(c6_rules::CityState::Bologna));
    crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        bol,
        UnitId::NONE,
        PlotId::new(3408),
        String::new(),
    );
    for (x, y) in [(a, b), (a, c), (a, bol), (b, bol), (b, m), (b, n), (a, m)] {
        w.set_met(x, y);
    }
    w.add_envoys(a, bol, 3);
    w.set_war(b, n, true);
    // Compare two possible access clocks. A T63 item expires before
    // the declaration. A later one can still signal a breach. Only the
    // end turn and the breach, not the identity of its item, survive.
    for end in [93, 96] {
        let mut terms = Terms::default();
        terms.request.open_borders = true;
        w.add_deal(Deal {
            from: a,
            to: b,
            active: true,
            expires: end,
            terms,
        });
        w.set_turn(93);
        w.set_active_player(a);
        assert_eq!(deals::after_tax(r, &mut w, &mut vec![]), end == 93);
    }
    w.edit_intelligence(|intel| {
        intel.record(
            a,
            b,
            Contact {
                since: 40,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
    assert!(w.state().diplomacy().has_open_borders(b, a));
    let mut events = vec![];
    war::declare_with_cause(r, i, &mut w, a, b, WarCause::Surprise, &mut events);
    assert!(!w.state().diplomacy().has_open_borders(b, a));
    w.set_active_player(b);
    assert!(deals::after_tax(r, &mut w, &mut events));
    assert!(w.state().diplomacy().deals().is_empty());
    assert!(!w.state().diplomacy().has_met(c, bol));
    w.set_turn(97);
    w.set_active_player(a);
    war::declare_with_cause(r, i, &mut w, a, c, WarCause::Surprise, &mut events);
    assert_eq!(w.state().diplomacy().war_starts(bol), 2);
    assert!(
        w.state()
            .players()
            .get(c)
            .unwrap()
            .discovered
            .contains(3409)
    );
    // Seat 1's influence signal follows all the resulting declarations.
    // Supply the minimum lead and the pre-existing wars as controls.
    w.set_active_player(b);
    w.add_envoys(b, m, 2);
    w.player_mut(b).unwrap().set_envoys_available(1);
    apply_send_envoy(&mut w, b, m);
    assert_eq!(w.state().suzerain(m), Some(b));
    assert_eq!(
        w.state().diplomacy().get(m, bol).initiated_war,
        Some(WarCause::Suzerain(b))
    );
    assert_eq!(w.state().diplomacy().war_starts(m), 3);
    let wonder = w.state().board().natural_wonder(PlotId::new(3409)).unwrap();
    let actual: Vec<_> = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|occ| {
            let Occurrence::Incident(item) = occ else {
                return None;
            };
            let name = match item.kind {
                Gossip::ReceivedWar => "RECEIVE_DOW",
                Gossip::DeclaredWar => "MAKE_DOW",
                Gossip::Renege => "TRADE_RENEGE",
                Gossip::Influence => "CITY_STATE_INFLUENCE",
                Gossip::Discovery(k) if k == wonder => "FIND_NATURAL_WONDER",
                _ => return None,
            };
            let other = item.other.map_or(Value::Null, |id| Value::from(id.index()));
            Some(serde_json::json!([
                item.turn,
                name,
                item.subject.index(),
                other
            ]))
        })
        .collect();
    assert_eq!(Value::Array(actual), pair["war_reports"]);
}

fn add_minors(w: &mut c6_state::WorldMut<'_>, last: u32) {
    let (r, i) = stock_rules();
    for _ in 8..=last {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with Preslav relations"]
fn gotm_218_opening_preslav_peace_without_contact() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    add_minors(&mut w, 15);
    let [a, preslav] = [0, 15].map(PlayerId::new);
    w.player_mut(preslav)
        .unwrap()
        .set_city_state(Some(c6_rules::CityState::Preslav));
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        preslav,
        UnitId::NONE,
        PlotId::new(3304),
        String::new(),
    );
    // Isolate OnCityLiberated. Use minimum leads and a qualifying era.
    w.set_world_era(c6_rules::Era::Medieval);
    w.set_turn(136);
    for minor in [8, 10, 11, 12, 14].map(PlayerId::new) {
        w.set_met(a, minor);
        w.add_envoys(a, minor, 3);
    }
    w.set_turn(140);
    w.set_met(a, preslav);
    crate::diplomacy::conquest::liberate(r, &mut w, city, a);
    assert_eq!(w.state().suzerain(preslav), Some(a));
    let d = w.state().diplomacy();
    let mut actual = vec![];
    for seat in 0..15 {
        let other = PlayerId::new(seat);
        let rel = d.get(other, preslav);
        if rel.peace_until != 0 {
            assert!(!rel.at_war);
            let met = if d.has_met(other, preslav) {
                rel.met_turn as i32
            } else {
                -1
            };
            actual.push(serde_json::json!([seat, met, rel.peace_until - 10]));
        }
    }
    assert_eq!(Value::Array(actual), pair["liberation_peace"]);
}
