//! Directed snapshots from the last complete Maya activation.
use super::*;
use crate::WorldMut;
use crate::diplomacy::{opinion, statements};
use c6_rules::{Alliance, modifier::opinion::Opinion::*};
use crate::state::diplomacy::{Deal, Terms, WarCause};

fn agreement(w: &mut WorldMut<'_>, turn: u32, a: u32, b: u32, alliance: Option<Alliance>) {
    w.set_turn(turn);
    let [from, to] = [a, b].map(PlayerId::new);
    w.set_met(from, to);
    w.add_deal(Deal {
        from,
        to,
        active: true,
        expires: turn + 30,
        terms: Terms {
            friendship: alliance.is_none(),
            alliance,
            ..Default::default()
        },
    });
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_maya_third_party_opinions() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let maya = PlayerId::new(6);
    let norway = PlayerId::new(4);
    // Supply only the relationships used in these samples. The T212
    // declarations have faded completely. Alliance types are controls.
    for id in 0..8 {
        w.set_met(maya, PlayerId::new(id));
    }
    use Alliance::*;
    let agreements = [
        (215, 6, 7, None),
        (217, 3, 5, None),
        (217, 3, 5, Some(Economic)),
        (220, 6, 7, Some(Economic)),
        (225, 2, 3, None),
        (225, 2, 7, None),
        (229, 1, 2, None),
        (230, 1, 3, None),
        (230, 1, 5, None),
        (231, 2, 7, Some(Research)),
        (232, 3, 7, None),
        (235, 1, 3, Some(Research)),
        (236, 5, 7, None),
        (236, 5, 7, Some(Cultural)),
        (237, 5, 6, None),
        (237, 5, 6, Some(Research)),
        (240, 3, 6, None),
        (240, 3, 6, Some(Cultural)),
    ];
    for turn in 215..=240 {
        for (_, a, b, kind) in agreements.into_iter().filter(|&(t, ..)| t == turn) {
            agreement(&mut w, turn, a, b, kind);
        }
        let target = match turn {
            230 => 5,
            235 => 3,
            237 => 7,
            238 => 6,
            _ => continue,
        };
        w.set_turn(turn);
        w.set_met(norway, PlayerId::new(target));
        statements::denounce(&mut w, norway, PlayerId::new(target), &mut vec![]);
    }
    w.set_turn(242);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    opinion::start(&mut w, maya);
    w.set_turn(243);
    let s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let d = s.diplomacy();
    for (other, friend, allied) in [(1, 8, 7), (2, 6, 6), (3, 5, 2), (5, 6, 8), (7, 8, 7)] {
        let sample = |kind| d.opinion(maya, PlayerId::new(other), kind).value;
        assert_eq!(
            (sample(FriendOfFriend), sample(AlliedWithFriend)),
            (friend, allied),
            "seat {other}"
        );
    }
    assert_eq!(d.opinion(maya, norway, DenouncedFriend).value, -8);
}

fn seats() -> GameState {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(8, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..6 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            64,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
    s
}

#[test]
fn pact_signal_direction_and_renewal_do_not_change_war_obligations() {
    use crate::diplomacy::{apply_declare_war, deals};
    let [low, high, attacker] = [0, 1, 2].map(PlayerId::new);
    for (from, to) in [(low, high), (high, low)] {
        let mut s = seats();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_met(attacker, low);
        agreement(
            &mut w,
            1,
            from.index() as u32,
            to.index() as u32,
            Some(Alliance::Economic),
        );
        let pact = |s: &GameState, a, b| s.diplomacy().opinion(a, b, DefensivePact).value;
        assert_eq!(pact(w.state(), to, from), 9);
        assert_eq!(pact(w.state(), from, to), 0);
        opinion::start(&mut w, from);
        opinion::start(&mut w, to);
        w.set_turn(31);
        w.renew_alliance(to, from, 61);
        assert_eq!(pact(w.state(), from, to), 0);
        assert_eq!(pact(w.state(), to, from), 0);
        w.set_turn(61);
        deals::settle(&mut w, &mut vec![]);
        let mut active = w.state().clone();
        apply_declare_war(
            &mut active.world_mut(&mut crate::SimRuntime::setup()),
            attacker,
            low,
        );
        assert!(active.is_at_war(attacker, high));
        assert!(active.diplomacy().has_met(attacker, high));
        w.set_turn(62);
        deals::settle(&mut w, &mut vec![]);
        opinion::start(&mut w, low);
        opinion::start(&mut w, high);
        assert_eq!(pact(w.state(), high, low), if to == high { 9 } else { 0 });
        assert_eq!(pact(w.state(), low, high), 0);
        apply_declare_war(&mut w, attacker, low);
        assert!(!w.state().is_at_war(attacker, high));
        assert!(!w.state().diplomacy().has_met(attacker, high));
        w.set_war(low, high, true);
        assert_eq!(pact(w.state(), high, low), 0);
        w.set_war(low, high, false);
        assert_eq!(pact(w.state(), high, low), if to == high { 9 } else { 0 });
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_mali_treaty_opinions() {
    use crate::diplomacy::deals;
    use c6_rules::modifier::opinion::Opinion;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let partners = [
        (3, Alliance::Economic),
        (6, Alliance::Research),
        (2, Alliance::Cultural),
        (5, Alliance::Military),
        (7, Alliance::Religious),
    ];
    let mali = PlayerId::new(0);
    let mut w = s.world_mut(&mut context);
    for turn in 44..=243 {
        w.set_turn(turn);
        deals::settle(&mut w, &mut vec![]);
        opinion::start(&mut w, mali);
        w.recover_opinions(mali);
        if turn == 243 {
            break;
        }
        for (seat, dates) in [
            (1, &[135, 166, 197, 228][..]),
            (2, &[73, 104]),
            (3, &[44, 75, 108]),
            (4, &[116, 147, 178, 209]),
            (5, &[95]),
            (6, &[59, 90]),
            (7, &[78, 109]),
        ] {
            if dates.contains(&turn) {
                agreement(&mut w, turn, 0, seat, None);
            }
        }
        if [119, 150, 181, 212].contains(&turn) {
            for (seat, kind) in partners {
                if turn != 119 {
                    agreement(&mut w, turn, 0, seat, None);
                }
                agreement(&mut w, turn, 0, seat, Some(kind));
                // Retire the friendship's standalone clock as in assets::Plan.
                let i = w
                    .state()
                    .diplomacy()
                    .deals()
                    .iter()
                    .position(|d| d.terms.friendship && d.to == PlayerId::new(seat))
                    .unwrap();
                w.remove_deal(i);
            }
        }
        for seat in 1..8 {
            let owner = PlayerId::new(seat);
            opinion::start(&mut w, owner);
            w.recover_opinions(owner);
        }
        if turn == 165 {
            s = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
            w = s.world_mut(&mut context);
        }
    }
    let d = w.state().diplomacy();
    for (seat, friend) in [(1, 8), (2, 9), (3, 6), (4, 6), (5, 6), (6, 9), (7, 9)] {
        let id = PlayerId::new(seat);
        assert!(!d.get(id, mali).alliance);
        let scores =
            |a, b| [Friendship, Opinion::Alliance, DefensivePact].map(|k| d.opinion(a, b, k).value);
        let ally = !matches!(seat, 1 | 4);
        assert_eq!(
            scores(id, mali),
            [friend, if ally { 15 } else { 0 }, if ally { 9 } else { 0 }],
            "seat {seat}"
        );
        assert_eq!(
            scores(mali, id),
            [if seat == 3 { 0 } else { 9 }, if ally { 18 } else { 0 }, 0],
            "seat {seat}"
        );
    }
}

#[test]
fn third_party_subject_rejoins_the_major_collection_on_revival() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [owner, other] = [0, 1].map(PlayerId::new);
    w.set_met(owner, other);
    agreement(&mut w, 1, 0, 2, None);
    agreement(&mut w, 1, 1, 2, None);
    w.mark_defeated(other);
    opinion::start(&mut w, owner);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(owner, other, FriendOfFriend)
            .value,
        0
    );
    w.revive(other);
    opinion::start(&mut w, owner);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(owner, other, FriendOfFriend)
            .value,
        6
    );
}

#[test]
fn third_party_opinions_follow_initiators_and_independent_clocks() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [owner, other, friend, enemy, reverse, mutual] = [0, 1, 2, 3, 4, 5].map(PlayerId::new);
    agreement(&mut w, 1, 0, 2, None);
    agreement(&mut w, 1, 0, 4, None);
    agreement(&mut w, 1, 1, 5, None);
    agreement(&mut w, 4, 1, 5, Some(Alliance::Research));
    w.begin_war(owner, mutual, WarCause::Formal);
    w.begin_war(other, friend, WarCause::Surprise);
    w.begin_war(reverse, other, WarCause::Surprise);
    statements::denounce(&mut w, owner, enemy, &mut vec![]);
    statements::denounce(&mut w, other, enemy, &mut vec![]);
    opinion::start(&mut w, owner);
    let sample = |w: &WorldMut<'_>, kind| w.state().diplomacy().opinion(owner, other, kind).value;
    assert_eq!(sample(&w, SurpriseWarOnFriend), 0);
    w.set_met(owner, other);
    w.set_turn(19);
    opinion::start(&mut w, owner);
    assert_eq!(sample(&w, SurpriseWarOnFriend), -4);
    assert_eq!(sample(&w, DenouncedEnemy), 3);
    assert_eq!(sample(&w, FriendOfEnemy), -3);
    assert_eq!(sample(&w, AlliedWithEnemy), -4);
    w.set_turn(30);
    w.renew_alliance(other, mutual, 60);
    w.mark_defeated(friend);
    w.begin_war(other, enemy, WarCause::Surprise);
    assert_eq!(sample(&w, AlliedWithEnemy), -4);
    opinion::start(&mut w, owner);
    assert_eq!(sample(&w, SurpriseWarOnFriend), 0);
    assert_eq!(sample(&w, SurpriseWarOnEnemy), 8);
    assert_eq!(sample(&w, DenouncedEnemy), 0);
    assert_eq!(sample(&w, FriendOfEnemy), -1);
    assert_eq!(sample(&w, AlliedWithEnemy), -8);
    w.set_turn(31);
    opinion::start(&mut w, owner);
    assert_eq!(sample(&w, FriendOfEnemy), 0);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_friendly_meeting_samples() {
    use crate::progression::boosts;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [mali, babylon, second, egypt, norway, korea, maya, seventh] =
        [0, 1, 2, 3, 4, 5, 6, 7].map(PlayerId::new);
    let r = stock_rules().0;
    // Supply only the directed flags required by positive v13 entries.
    // No choice or first-contact date is inferred from an absent entry.
    for id in [babylon, second, egypt, norway, korea, maya] {
        w.set_met(mali, id);
        for (owner, other) in [(mali, id), (id, mali)] {
            if owner == mali || [babylon, second, maya].contains(&owner) {
                let mut h = w.state().diplomacy().get(owner, other).history;
                h.had_friendly_meeting = true;
                w.set_diplomatic_history(owner, other, h);
            }
        }
    }
    let score = |w: &WorldMut<'_>, a, b| w.state().diplomacy().opinion(a, b, FriendlyMeeting);
    boosts::met(r, &mut w, babylon, mali); // Duplicate contact.
    assert_eq!(score(&w, mali, babylon).value, 0);
    // Representative later contacts for owners without dated samples here.
    boosts::met(r, &mut w, mali, seventh);
    boosts::met(r, &mut w, second, maya);
    assert_eq!(score(&w, mali, babylon).value, 2);
    assert_eq!(score(&w, babylon, mali).value, 0);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(229);
    // Recorded satellite survey, moments 2032–35.
    boosts::met(r, &mut w, babylon, korea);
    assert_eq!(score(&w, babylon, mali).value, 2);
    boosts::met(r, &mut w, babylon, egypt);
    w.set_turn(243);
    for seat in 1..8 {
        let id = PlayerId::new(seat);
        assert_eq!(score(&w, mali, id).value, if seat == 7 { 0 } else { 2 });
        assert_eq!(
            score(&w, id, mali).value,
            if matches!(seat, 1 | 2 | 6) { 2 } else { 0 }
        );
    }
}

fn income(w: &mut WorldMut<'_>, id: PlayerId, ticks: i64) {
    use crate::state::income::{TICK, TreasuryIncome};
    w.player_mut(id)
        .unwrap()
        .set_treasury_income(TreasuryIncome {
            net: ticks * TICK,
            excluding_trade: -ticks * TICK,
        });
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_lord_of_mines_rank_bands() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_MANSA_MUSA");
    assert_eq!(pair["seat"]["players"], 8);
    assert_eq!(pair["end"]["turn"], 243);
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mali = PlayerId::new(0);
    // First recorded friendship gives a latest possible contact.
    for (turn, seat) in [
        (44, 3),
        (59, 6),
        (73, 2),
        (78, 7),
        (95, 5),
        (116, 4),
        (135, 1),
    ] {
        w.set_turn(turn);
        w.set_met(mali, PlayerId::new(seat));
    }
    w.set_turn(243);
    // v13 scores by subject. The archive does not give net income here.
    // Rotate all ranks through every seat, never selecting a reconstruction.
    let observed = [0, -8, 0, -8, 8, 0, -8];
    let mut compatible = observed.map(|_| Vec::new());
    for shift in 0..8 {
        for seat in 0..8 {
            income(&mut w, PlayerId::new(seat), -i64::from((seat + shift) % 8));
        }
        opinion::start(&mut w, mali);
        for seat in 1..8 {
            let rank = (seat + shift) % 8 + 1;
            let score = w
                .state()
                .diplomacy()
                .opinion(mali, PlayerId::new(seat), LordOfMines);
            assert_eq!(score.value, [8, 8, 0, 0, 0, -8, -8, -8][rank as usize - 1]);
            let i = seat as usize - 1;
            if score.value == observed[i] {
                compatible[i].push(rank);
            }
        }
    }
    for (i, mut ranks) in compatible.into_iter().enumerate() {
        ranks.sort_unstable();
        let expected: &[u32] = match i + 1 {
            5 => &[1, 2],
            2 | 4 | 7 => &[6, 7, 8],
            _ => &[3, 4, 5],
        };
        assert_eq!(ranks, expected);
    }
}

#[test]
fn lord_of_mines_uses_first_contact_and_living_majors_last_tax() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [owner, subject, unknown, fourth, fifth, sixth] = [0, 1, 2, 3, 4, 5].map(PlayerId::new);
    w.player_mut(owner)
        .unwrap()
        .set_leader(Some(Leader::MansaMusa));
    w.set_turn(17);
    w.set_met(owner, subject);
    w.set_turn(26);
    w.set_met(subject, owner);
    w.set_war(owner, subject, true);
    w.set_war(fourth, fifth, true);
    assert_eq!(w.state().diplomacy().get(fifth, fourth).met_turn, 26);
    assert_eq!(w.state().diplomacy().get(subject, owner).met_turn, 17);
    let score = |w: &WorldMut<'_>| {
        w.state()
            .diplomacy()
            .opinion(owner, subject, LordOfMines)
            .value
    };
    opinion::start(&mut w, owner);
    assert_eq!(score(&w), 0);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(27);
    income(&mut w, owner, 1);
    opinion::start(&mut w, owner);
    assert_eq!(score(&w), 8); // five tied at rank two
    income(&mut w, unknown, 1);
    opinion::start(&mut w, subject);
    assert_eq!(score(&w), 8);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(subject, owner, LordOfMines)
            .value,
        0
    );
    opinion::start(&mut w, owner);
    assert_eq!(score(&w), 0);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(owner, unknown, LordOfMines)
            .value,
        0
    );
    income(&mut w, fourth, 1);
    opinion::start(&mut w, owner);
    assert_eq!(score(&w), 0); // rank four is below 4.2
    w.mark_defeated(sixth);
    opinion::start(&mut w, owner);
    assert_eq!(score(&w), -8);
    w.revive(sixth);
    opinion::start(&mut w, owner);
    assert_eq!(score(&w), 0);
}
