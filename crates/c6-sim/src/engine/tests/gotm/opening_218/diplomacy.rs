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

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with city-state influence flags"]
fn gotm_218_opening_withdrawing_follower_requests_peace_even_when_attacked_last() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    add_minors(&mut w, 14);
    let [a, b, old, challenger, minor, nine, z, m, bol] =
        [0, 2, 5, 6, 8, 9, 11, 12, 14].map(PlayerId::new);
    for (host, patron) in [(minor, old), (nine, b), (z, a), (m, a), (bol, a)] {
        w.set_met(host, patron);
        w.add_envoys(patron, host, 3);
    }
    // Supply the major fronts, then replay the recorded minor pairs
    // in order so the last initiator and both blocks survive.
    for (major, followers) in [(a, &[z, m, bol][..]), (b, &[nine][..])] {
        w.set_war(major, old, true);
        w.begin_war(minor, major, WarCause::Suzerain(old));
        for &id in followers {
            w.begin_war(id, old, WarCause::Suzerain(major));
        }
    }
    w.set_war(old, challenger, true);
    w.begin_war(minor, challenger, WarCause::Suzerain(old));
    for row in pair["withdrawal_wars"].as_array().unwrap() {
        w.set_turn(num(&row[0]));
        let actor = PlayerId::new(num(&row[1]));
        let patron = w.state().suzerain(actor).unwrap();
        w.begin_war(
            actor,
            PlayerId::new(num(&row[2])),
            WarCause::Suzerain(patron),
        );
    }
    w.set_turn(119);
    w.add_envoys(challenger, minor, 2);
    w.player_mut(challenger).unwrap().set_envoys_available(1);
    apply_send_envoy(&mut w, challenger, minor);
    assert_eq!(w.state().suzerain(minor), None);
    let d = w.state().diplomacy();
    assert!(d.war_mask(minor).is_empty());
    let blocks = [z, m, bol].map(|id| {
        assert_eq!(d.get(minor, id).peace_until, 0);
        [
            d.get(id, minor).influence_blocked as u8,
            d.get(minor, id).influence_blocked as u8,
        ]
    });
    assert_eq!(serde_json::json!(blocks), pair["withdrawal_blocks"]);
    let peace: Vec<_> = w
        .take_progress()
        .filter_map(|delta| match delta {
            c6_state::Delta::PatronageWar {
                a,
                b,
                declared: false,
            } => Some((a, b)),
            _ => None,
        })
        .collect();
    assert_eq!(
        peace,
        [a, b, challenger, nine, z, m, bol].map(|id| (minor, id))
    );
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the turn 143 declarations"]
fn gotm_218_opening_seat_nine_breaks_the_tie_and_declares_last() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    add_minors(&mut w, 15);
    let [a, b, c, patron, minor] = [0, 1, 2, 4, 9].map(PlayerId::new);
    let followers = [8, 10, 11, 12, 14, 15].map(PlayerId::new);
    // Enable the incident ledger with Indonesia's recorded contact.
    w.set_turn(71);
    w.set_met(a, patron);
    w.edit_intelligence(|intel| {
        intel.record(
            a,
            patron,
            Contact {
                since: 71,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
    w.set_turn(143);
    w.set_war(patron, a, true);
    for id in followers {
        w.set_met(a, id);
        w.add_envoys(a, id, 3);
        w.begin_war(id, patron, WarCause::Suzerain(a));
    }
    // Model the final effective counts with real tokens. The source
    // and establishment dates of the virtual envoys are unknown.
    for (id, count) in [(a, 1), (b, 6), (c, 6), (patron, 5)] {
        w.set_met(id, minor);
        w.add_envoys(id, minor, count);
    }
    w.player_mut(patron).unwrap().set_envoys_available(2);
    apply_send_envoy(&mut w, patron, minor);
    assert_eq!(w.state().suzerain(minor), None);
    apply_send_envoy(&mut w, patron, minor);
    assert_eq!(w.state().suzerain(minor), Some(patron));
    assert_eq!(w.state().effective_envoys(a, minor), 1);
    let d = w.state().diplomacy();
    for id in followers {
        assert_eq!(
            d.get(minor, id).initiated_war,
            Some(WarCause::Suzerain(patron))
        );
        assert!(d.get(minor, id).influence_blocked && d.get(id, minor).influence_blocked);
    }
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
    assert_eq!(serde_json::json!(actual), pair["seat_nine_reports"]);
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the defeat and peace records"]
fn gotm_218_opening_blocks_survive_defeat_and_reverse_declarations() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    add_minors(&mut w, 15);
    let [a, one, two, seven, m, dead, preslav] = [0, 1, 2, 7, 12, 13, 15].map(PlayerId::new);
    // Isolate the direct reset and the later reverse declaration. The
    // original major war types don't affect the recipient's block.
    w.set_turn(52);
    w.set_war(two, preslav, true);
    w.set_turn(65);
    w.mark_defeated(preslav);
    w.reset_wars_on_defeat(preslav);
    assert!(!w.state().is_at_war(two, preslav));
    w.set_turn(84);
    w.set_war(one, m, true);
    w.set_turn(102);
    w.begin_war(m, one, WarCause::Suzerain(a));

    // One declaration each way suffices to install both blocks.
    let followers = [11, 12, 14].map(PlayerId::new);
    w.set_turn(115);
    for host in followers {
        w.begin_war(host, dead, WarCause::Suzerain(a));
        w.begin_war(dead, host, WarCause::Suzerain(seven));
    }
    w.set_turn(121);
    w.mark_defeated(dead);
    w.reset_wars_on_defeat(dead);
    let d = w.state().diplomacy();
    let blocks = followers.map(|host| {
        assert!(!d.at_war(host, dead));
        assert_eq!(d.get(host, dead).peace_until, 131);
        [
            d.get(host, dead).influence_blocked as u8,
            d.get(dead, host).influence_blocked as u8,
        ]
    });
    assert_eq!(serde_json::json!(blocks), pair["seat_thirteen_blocks"]);

    w.set_turn(131);
    w.end_war(m, one, true);
    w.set_turn(140);
    w.revive(preslav);
    w.begin_war(preslav, two, WarCause::Suzerain(a));
    let blocks = [(two, preslav), (one, m)].map(|(attacker, host)| {
        w.player_mut(attacker).unwrap().set_envoys_available(1);
        assert_eq!(
            crate::diplomacy::can_send_envoy(w.state(), attacker, host),
            Err("influence blocked by declaration of war")
        );
        w.state().diplomacy().get(attacker, host).influence_blocked as u8
    });
    assert_eq!(serde_json::json!(blocks), pair["former_attackers"]);
    // Counterfactual control for the direction of explicit peace.
    w.end_war(two, preslav, true);
    assert!(crate::diplomacy::can_send_envoy(w.state(), two, preslav).is_ok());
}

mod ambassadors;

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with explicit sight and outgoing links"]
fn gotm_218_opening_zanzibar_sight_is_still_blocked_after_liberation() {
    use c6_core::BitMask64;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    add_minors(&mut w, 15);
    let [a, one, two, six, seven, z, m, preslav] = [0, 1, 2, 6, 7, 11, 12, 15].map(PlayerId::new);
    w.set_turn(52);
    w.set_war(two, preslav, true);
    w.set_turn(65);
    w.mark_defeated(preslav);
    w.reset_wars_on_defeat(preslav);
    w.set_turn(84);
    w.set_war(one, m, true);
    w.set_turn(93);
    w.set_war(a, one, true);
    w.set_turn(102);
    // Keep the inherited front active during Zanzibar's restoration.
    crate::diplomacy::influence::grant(r, &mut w, a, m, 3);
    // Isolate the last declaration. Earlier withdrawals are undated.
    w.set_turn(111);
    w.begin_war(z, a, WarCause::Suzerain(one));
    w.mark_defeated(z);
    w.reset_wars_on_defeat(z);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_turn(114);
    w.revive(z);
    // Probe a saved donor-only plot. The warrior is a control source.
    let site = PlotId::new(1808);
    assert_eq!(
        pair["zanzibar_exclusive"],
        serde_json::json!([
            1725, 1726, 1727, 1728, 1808, 1809, 1810, 1811, 1812, 1896, 1897
        ])
    );
    world::spawn_unit(r, &mut w, z, i.warrior, site, None);
    crate::diplomacy::influence::grant(r, &mut w, a, z, 3);
    w.set_turn(131);
    war::peace(r, &mut w, a, one, &mut Vec::new());
    w.set_turn(136);
    crate::diplomacy::influence::grant(r, &mut w, a, z, 1);
    w.set_turn(140);
    w.revive(preslav);
    w.begin_war(preslav, two, WarCause::Suzerain(a));
    w.set_turn(143);
    w.set_emergency_access(six, seven, true);
    w.set_war(seven, six, true);
    let d = w.state().diplomacy();
    let counts = [(z, a), (two, preslav), (seven, six), (one, m)]
        .map(|(x, y)| [d.get(x, y).sight_blockers, d.get(y, x).sight_blockers]);
    assert_eq!(serde_json::json!(counts), pair["sight_blocks"]);
    assert_eq!(w.state().suzerain(z), Some(a));
    for (donor, viewer) in [(z, a), (seven, six), (six, seven)] {
        let mask = visibility::recipients(r, w.state(), BitMask64::bit(donor.index()));
        assert!(!mask.contains(viewer.index()));
    }
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    assert!(
        w.state()
            .players()
            .get(z)
            .unwrap()
            .visible
            .contains(site.index())
    );
    assert!(
        !w.state()
            .players()
            .get(a)
            .unwrap()
            .discovered
            .contains(site.index())
    );
    // Control only. A Great Person requesting peace in reverse
    // releases the donor without changing patronage.
    crate::diplomacy::influence::take_suzerainty(r, &mut w, a, z, &mut Vec::new());
    assert!(
        w.state()
            .players()
            .get(a)
            .unwrap()
            .discovered
            .contains(site.index())
    );
    visibility::refresh_all(r, &mut w, &mut rt);
    assert!(
        w.state()
            .players()
            .get(a)
            .unwrap()
            .visible
            .contains(site.index())
    );
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with explicit hidden layers"]
fn gotm_218_opening_live_detection_across_the_turn_143_declaration() {
    fn publish(game: &mut Simulator) {
        game.runtime
            .sync_spatial(&game.rules, &game.state, &mut game.deltas);
        game.publish_sight();
        game.runtime
            .sync_spatial(&game.rules, &game.state, &mut game.deltas);
    }
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pair["blocked_detection"],
        serde_json::json!([
            [
                53,
                28,
                [
                    4018, 4102, 4186, 4190, 4191, 4271, 4274, 4275, 4356, 4357, 4358
                ]
            ],
            [35, 33, []],
            [197, 184, [327, 328, 329, 411, 579]],
            [0, 0, []]
        ])
    );
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::Gitarja);
    let [six, seven] = [6, 7].map(PlayerId::new);
    let [old, new, remote] = [3594, 3671, 327].map(PlotId::new);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(142);
    w.set_met(six, seven);
    // Isolate one sightless explicit contribution and a moving source.
    // The earlier positions and registration dates are control inputs.
    w.retain_detection(&[(seven, remote)]);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let unit = world::spawn_unit(r, &mut w, six, i.warrior, old, None);
    w.set_emergency_access(six, seven, true);
    publish(&mut sim);
    let check = |sim: &Simulator, viewer, plot: PlotId, sight, detection| {
        let p = sim.state.players().get(viewer).unwrap();
        assert_eq!(
            (
                p.visible.contains(plot.index()),
                p.detection.contains(plot.index())
            ),
            (sight, detection)
        );
    };
    check(&sim, six, remote, false, true);
    check(&sim, seven, old, true, true);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_turn(143);
    w.set_war(seven, six, true);
    w.move_unit(unit, new);
    publish(&mut sim);
    check(&sim, six, remote, false, true);
    check(&sim, seven, old, false, true);
    check(&sim, seven, new, false, false);
    let encoded = serde_json::to_vec(sim.state()).unwrap();
    let mut resumed = Simulator::from_snapshot(serde_json::from_slice(&encoded).unwrap())
        .with_runtime_verification(true);
    for game in [&mut sim, &mut resumed] {
        // Counterfactual peace, then ordinary grant removal and renewal.
        game.state
            .world_mut(&mut game.deltas)
            .end_war(seven, six, true);
        publish(game);
        check(game, seven, new, true, false);
        check(game, seven, old, false, true);
        check(game, six, remote, false, true);
        game.state
            .world_mut(&mut game.deltas)
            .set_emergency_access(six, seven, false);
        publish(game);
        check(game, six, remote, false, false);
        check(game, seven, old, false, true);
        game.state
            .world_mut(&mut game.deltas)
            .set_emergency_access(six, seven, true);
        publish(game);
        check(game, seven, new, true, true);
        check(game, six, remote, false, true);
    }
    assert_eq!(sim.state, resumed.state);
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with explicit hidden layers"]
fn gotm_218_opening_liberated_donor_waits_for_a_new_placement_to_detect() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["blocked_detection"][3], serde_json::json!([0, 0, []]));
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::Gitarja);
    let [a, one, z] = [0, 1, 11].map(PlayerId::new);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    add_minors(&mut w, 11);
    w.set_turn(111);
    w.begin_war(z, a, WarCause::Suzerain(one));
    w.mark_defeated(z);
    w.reset_wars_on_defeat(z);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let publish = |g: &mut Simulator| {
        g.runtime.sync_spatial(&g.rules, &g.state, &mut g.deltas);
        g.publish_sight();
        g.runtime.sync_spatial(&g.rules, &g.state, &mut g.deltas);
    };
    let [old, new] = [1808, 1812].map(PlotId::new);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_turn(114);
    w.revive(z);
    // As in the ordinary sight control, the warrior is hypothetical.
    let unit = world::spawn_unit(r, &mut w, z, i.warrior, old, None);
    crate::diplomacy::influence::grant(r, &mut w, a, z, 3);
    publish(&mut sim);
    let report = |g: &Simulator, plot: PlotId| {
        let p = g.state.players().get(a).unwrap();
        (
            p.visible.contains(plot.index()),
            p.detection.contains(plot.index()),
        )
    };
    assert_eq!(report(&sim, old), (false, false));
    crate::diplomacy::influence::take_suzerainty(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        a,
        z,
        &mut Vec::new(),
    );
    publish(&mut sim);
    assert_eq!(report(&sim, old), (true, false));
    let mut cold = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    for g in [&mut sim, &mut cold] {
        g.state.world_mut(&mut g.deltas).move_unit(unit, new);
        publish(g);
        assert_eq!(report(g, old), (false, false));
        assert_eq!(report(g, new), (true, true));
        assert!(
            g.state
                .players()
                .get(a)
                .unwrap()
                .detection_offsets
                .is_empty()
        );
    }
    assert_eq!(sim.state, cold.state);
}
