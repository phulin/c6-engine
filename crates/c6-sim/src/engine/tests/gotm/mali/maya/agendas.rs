use super::*;
use crate::diplomacy::{agendas, opinion};
use c6_rules::{OpeningAgenda::*, modifier::opinion::Opinion::*};

fn seats() -> GameState {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(30, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for agenda in [FunLoving, Industrialist, Devout] {
        let mut p = Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            180,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        );
        p.opening_agenda = Some(agenda);
        w.add_player(p);
    }
    s
}

#[test]
fn happiness_waits_for_contact_and_keeps_the_last_structure_sample() {
    let (r, i) = stock_rules();
    let mut s = seats();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [owner, other, third] = [0, 1, 2].map(PlayerId::new);
    maya(&mut w, owner);
    let ours = found(&mut w, owner, 65);
    let theirs = found(&mut w, other, 75);
    let unrelated = found(&mut w, third, 85);
    let score = |s: &GameState| {
        [HighHappiness, LowHappiness].map(|k| s.diplomacy().opinion(owner, other, k).value)
    };
    let advantage = |w: &mut WorldMut<'_>, winner, loser| {
        w.edit_city(winner, |c| {
            c.luxury_amenities = 12;
            c.weariness_amenities = 0;
        });
        w.edit_city(loser, |c| {
            c.luxury_amenities = 0;
            c.weariness_amenities = 12;
        });
    };
    advantage(&mut w, theirs, ours);
    complete(&mut w, theirs, ProductionItem::Building(i.granary));
    w.set_turn(49);
    w.set_met(owner, other);
    w.set_turn(78);
    opinion::start(&mut w, owner);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut log);
    w.set_turn(79);
    opinion::start(&mut w, other);
    advantage(&mut w, ours, theirs);
    assert_eq!(score(w.state()), [0, 0]);
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [6, 0]);
    complete(&mut w, unrelated, ProductionItem::Building(i.monument));
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [6, 0]);
    crate::progression::government::pillage_building(r, &mut w, theirs, i.granary);
    assert_eq!(score(w.state()), [0, -6]);
    advantage(&mut w, theirs, ours);
    complete(&mut w, theirs, ProductionItem::RepairBuilding(i.granary));
    assert_eq!(score(w.state()), [6, 0]);
    w.edit_city(ours, |c| {
        c.weariness_amenities = 0;
        c.luxury_amenities = 12;
    });
    complete(&mut w, ours, ProductionItem::Building(i.monument));
    assert_eq!(score(w.state()), [0, 0]);
}

#[test]
fn district_and_removal_sample_average_grades_instead_of_total_amenities() {
    let (r, i) = stock_rules();
    let mut s = seats();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [owner, other] = [0, 1].map(PlayerId::new);
    let kind = maya(&mut w, owner);
    let ours = found(&mut w, owner, 65);
    let theirs = found(&mut w, other, 75);
    let another = found(&mut w, other, 85);
    complete(&mut w, ours, ProductionItem::Building(i.monument));
    w.set_turn(10);
    w.set_met(owner, other);
    w.set_turn(40);
    opinion::start(&mut w, owner);
    let score = |s: &GameState| {
        [HighHappiness, LowHappiness].map(|k| s.diplomacy().opinion(owner, other, k).value)
    };
    // One ecstatic and one revolting city give a mean of 3 regardless
    // of how far the second city falls below the lowest threshold.
    w.edit_city(theirs, |c| c.luxury_amenities = 12);
    w.edit_city(another, |c| c.weariness_amenities = 50);
    w.edit_city(ours, |c| c.weariness_amenities = 20);
    let plot = PlotId::new(66);
    w.transfer_territory(ours, plot);
    complete(&mut w, ours, ProductionItem::District { kind, plot });
    assert_eq!(score(w.state()), [6, 0]);
    w.edit_city(ours, |c| {
        c.weariness_amenities = 0;
        c.luxury_amenities = 12;
    });
    crate::progression::government::remove_building(r, &mut w, ours, i.monument);
    assert_eq!(score(w.state()), [0, -6]);
}

#[test]
fn yield_comparison_uses_previous_stats_until_the_next_owner_start() {
    let r = stock_rules().0;
    let mut s = seats();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [subject, owner] = [0, 1].map(PlayerId::new);
    w.set_turn(1);
    w.set_met(owner, subject);
    let city = found(&mut w, subject, 65);
    w.player_mut(subject)
        .unwrap()
        .set_agenda_yields_q8([40 * 256, 0]);
    w.player_mut(owner)
        .unwrap()
        .set_agenda_yields_q8([20 * 256, 0]);
    let score = |s: &GameState| {
        [HighIndustry, LowIndustry].map(|k| s.diplomacy().opinion(owner, subject, k).value)
    };
    w.set_turn(30);
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [0, 0]);
    w.set_turn(31);
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [6, 0]);
    agendas::stats(r, &mut w, subject);
    assert_eq!(
        w.state().players().get(subject).unwrap().agenda_yields_q8[0] >> 8,
        i64::from(economy::city_output_whole(r, w.state(), city)[1])
    );
    opinion::start(&mut w, subject);
    assert_eq!(score(w.state()), [6, 0]);
    w.set_turn(32);
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [0, -6]);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_agenda_yield_samples() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["end"]["turn"], 243);
    let mali = PlayerId::new(0);
    // Devout is early-only. Industrialist is the only possible civic
    // slot for Mali's evidenced pair. The exact completion turn is unknown.
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(mali).unwrap().set_opening_agenda(Some(Devout));
    w.player_mut(mali)
        .unwrap()
        .set_civic_agenda(Some(Industrialist));
    // Seat 7 is early-only too. Norway's Industry alone does not identify
    // a slot. Exercise both possibilities below without selecting one.
    let norway = PlayerId::new(4);
    let observer = PlayerId::new(7);
    w.player_mut(observer)
        .unwrap()
        .set_opening_agenda(Some(Devout));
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
    // Whole city histories are sensitivity controls, not the Stats cache.
    // Include only city records present on that date, across transfers.
    for t in ["241", "242", "243"] {
        for id in 0..8 {
            let yields = ["Production", "Faith"].map(|key| {
                pair["city_entities"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|c| num(&c["owner"]) == id)
                    .filter_map(|c| c[key][t].as_i64())
                    .sum::<i64>()
                    * 256
            });
            w.player_mut(PlayerId::new(id))
                .unwrap()
                .set_agenda_yields_q8(yields);
        }
        w.set_turn(242);
        for civic in [false, true] {
            let mut p = w.player_mut(norway).unwrap();
            p.set_opening_agenda((!civic).then_some(Industrialist));
            p.set_civic_agenda(civic.then_some(Industrialist));
            opinion::start(&mut w, norway);
            assert_eq!(
                w.state()
                    .diplomacy()
                    .opinion(norway, mali, HighIndustry)
                    .value,
                6
            );
        }
        opinion::start(&mut w, observer);
        assert_eq!(
            w.state()
                .diplomacy()
                .opinion(observer, mali, HighFaith)
                .value,
            6
        );
        w.set_turn(243);
        opinion::start(&mut w, mali);
        for (agenda, high, low) in [
            (Industrialist, HighIndustry, LowIndustry),
            (Devout, HighFaith, LowFaith),
        ] {
            let scores = [1, 2, 3, 4, 5, 6, 7].map(|seat| {
                [high, low]
                    .map(|k| {
                        w.state()
                            .diplomacy()
                            .opinion(mali, PlayerId::new(seat), k)
                            .value
                    })
                    .into_iter()
                    .sum::<i32>()
            });
            if agenda == Devout {
                assert_eq!(scores, [-6; 7]);
            } else {
                // Seat 5 crosses the boundary between adjacent whole samples.
                // The actual opinion is -6. These samples cannot establish it.
                assert_eq!(
                    scores,
                    [0, -6, -6, -6, if t == "241" { -6 } else { 0 }, 6, -6]
                );
            }
        }
    }
}

#[test]
fn nationalism_attaches_only_the_new_trait_and_keeps_the_opening_clock() {
    let (r, i) = stock_rules();
    let mut s = seats();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [a, b, c] = [0, 1, 2].map(PlayerId::new);
    w.set_turn(1);
    w.set_met(a, b);
    w.set_met(b, c);
    w.player_mut(a)
        .unwrap()
        .set_opening_agenda(Some(StandingArmy));
    w.player_mut(a).unwrap().set_land_military_strength(100);
    w.player_mut(b).unwrap().set_land_military_strength(120);
    w.player_mut(a).unwrap().set_military_strength(999);
    w.player_mut(a)
        .unwrap()
        .set_pending_civic_agenda(Some(Sycophant));
    w.edit_age(b, |p| p.age = Age::Heroic);
    w.set_turn(30);
    opinion::start(&mut w, a);
    let scores = |s: &GameState| {
        [
            HighStandingArmy,
            LowStandingArmy,
            SycophantGolden,
            SycophantDark,
        ]
        .map(|k| s.diplomacy().opinion(a, b, k).value)
    };
    assert_eq!(scores(w.state()), [0; 4]);
    w.set_turn(31);
    opinion::start(&mut w, a);
    assert_eq!(scores(w.state()), [6, 0, 0, 0]);
    w.player_mut(b).unwrap().set_land_military_strength(83);
    crate::progression::grant_civic(r, &mut w, a, i.c_nationalism);
    assert_eq!(scores(w.state()), [6, 0, 6, 0]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut log);
    w.edit_age(b, |p| p.age = Age::Dark);
    assert_eq!(scores(w.state()), [6, 0, 0, -6]);
    w.set_turn(32);
    opinion::start(&mut w, a);
    assert_eq!(scores(w.state()), [0, -6, 0, -6]);
    w.player_mut(c)
        .unwrap()
        .set_pending_civic_agenda(Some(Industrialist));
    w.player_mut(c)
        .unwrap()
        .set_agenda_yields_q8([10 * 256, 50 * 256]);
    w.player_mut(b)
        .unwrap()
        .set_agenda_yields_q8([50 * 256, 10 * 256]);
    crate::progression::grant_civic(r, &mut w, c, i.c_nationalism);
    let pair =
        |s: &GameState| [HighIndustry, LowFaith].map(|k| s.diplomacy().opinion(c, b, k).value);
    assert_eq!(pair(w.state()), [6, 0]);
    opinion::start(&mut w, c);
    assert_eq!(pair(w.state()), [6, -6]);
}

#[test]
fn civic_happiness_samples_existing_cities_and_capped_traits_stay_out() {
    let (r, i) = stock_rules();
    let mut s = seats();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [a, b, c] = [0, 1, 2].map(PlayerId::new);
    let theirs = found(&mut w, a, 65);
    let ours = found(&mut w, b, 75);
    w.edit_city(theirs, |c| c.luxury_amenities = 12);
    w.edit_city(ours, |c| c.weariness_amenities = 20);
    w.set_turn(1);
    w.set_met(a, b);
    w.set_turn(31);
    w.player_mut(b)
        .unwrap()
        .set_pending_civic_agenda(Some(FunLoving));
    crate::progression::grant_civic(r, &mut w, b, i.c_nationalism);
    assert_eq!(w.state().diplomacy().opinion(b, a, HighHappiness).value, 6);
    w.player_mut(c)
        .unwrap()
        .set_pending_civic_agenda(Some(FunLoving));
    crate::progression::grant_civic(r, &mut w, c, i.c_nationalism);
    assert_eq!(w.state().players().get(c).unwrap().civic_agenda, None);
}

#[test]
fn identified_human_draws_once_on_nationalism() {
    let (r, i) = stock_rules();
    let mut s = seats();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(2);
    w.player_mut(a).unwrap().set_leader(Some(Leader::MansaMusa));
    w.player_mut(a)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
    let seed = w.state().rng().gameplay.seed();
    crate::progression::grant_civic(r, &mut w, a, i.c_nationalism);
    let chosen = w.state().players().get(a).unwrap().civic_agenda.unwrap();
    assert!(c6_rules::RandomAgenda::NATIONALISM.contains(&chosen));
    assert_ne!(chosen, MoneyGrubber);
    let after = w.state().rng().gameplay.seed();
    assert_ne!(seed, after);
    crate::progression::grant_civic(r, &mut w, a, i.c_nationalism);
    assert_eq!(after, w.state().rng().gameplay.seed());
}
