use super::*;
use crate::diplomacy::{agendas, opinion};
use c6_core::{BuildingKind, CivicKind, DistrictKind};
use c6_rules::{OpeningAgenda::*, modifier::opinion::Opinion::*};

mod france;
mod land;

fn seats() -> GameState {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(30, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
            c6_core::GovernmentKind::Chiefdom,
        );
        p.opening_agenda = Some(agenda);
        w.add_player(p);
    }
    s
}

#[test]
fn happiness_waits_for_contact_and_keeps_the_last_structure_sample() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    complete(
        &mut w,
        theirs,
        ProductionItem::Building(BuildingKind::Granary),
    );
    w.set_turn(49);
    w.set_met(owner, other);
    w.set_turn(78);
    opinion::start(&mut w, owner);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(79);
    opinion::start(&mut w, other);
    advantage(&mut w, ours, theirs);
    assert_eq!(score(w.state()), [0, 0]);
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [6, 0]);
    complete(
        &mut w,
        unrelated,
        ProductionItem::Building(BuildingKind::Monument),
    );
    opinion::start(&mut w, owner);
    assert_eq!(score(w.state()), [6, 0]);
    crate::progression::government::pillage_building(&mut w, theirs, BuildingKind::Granary);
    assert_eq!(score(w.state()), [0, -6]);
    advantage(&mut w, theirs, ours);
    complete(
        &mut w,
        theirs,
        ProductionItem::RepairBuilding(BuildingKind::Granary),
    );
    assert_eq!(score(w.state()), [6, 0]);
    w.edit_city(ours, |c| {
        c.weariness_amenities = 0;
        c.luxury_amenities = 12;
    });
    complete(
        &mut w,
        ours,
        ProductionItem::Building(BuildingKind::Monument),
    );
    assert_eq!(score(w.state()), [0, 0]);
}

#[test]
fn district_and_removal_sample_average_grades_instead_of_total_amenities() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [owner, other] = [0, 1].map(PlayerId::new);
    let kind = maya(&mut w, owner);
    let ours = found(&mut w, owner, 65);
    let theirs = found(&mut w, other, 75);
    let another = found(&mut w, other, 85);
    complete(
        &mut w,
        ours,
        ProductionItem::Building(BuildingKind::Monument),
    );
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
    crate::progression::government::remove_building(&mut w, ours, BuildingKind::Monument);
    assert_eq!(score(w.state()), [0, -6]);
}

#[test]
fn yield_comparison_uses_previous_stats_until_the_next_owner_start() {
    let r = stock_rules();
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    agendas::stats(&mut w, subject);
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
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    // The strongest and weakest relative totals include every possible
    // discarded Q8 remainder. The whole samples are a third control.
    for extreme in [-1, 0, 1] {
        // Whole city histories are sensitivity controls, not the Stats cache.
        // Include only city records present on that date, across transfers.
        for t in ["241", "242", "243"] {
            for id in 0..8 {
                let yields = ["Production", "Faith"].map(|key| {
                    let samples = pair["city_entities"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|c| num(&c["owner"]) == id)
                        .filter_map(|c| c[key][t].as_i64());
                    let upper = (id == 0 && extreme == 1) || (id != 0 && extreme == -1);
                    samples
                        .map(|x| x * 256 + if upper { 255 } else { 0 })
                        .sum::<i64>()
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
                    let korea = if t == "241" || (t == "242" && extreme == 1) {
                        -6
                    } else {
                        0
                    };
                    let maya = if t == "241" && extreme == 1 { 0 } else { 6 };
                    assert_eq!(scores, [0, -6, -6, -6, korea, maya, -6]);
                }
            }
        }
    }
}

#[test]
fn nationalism_attaches_only_the_new_trait_and_keeps_the_opening_clock() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    crate::progression::grant_civic(&mut w, a, CivicKind::Nationalism);
    assert_eq!(scores(w.state()), [6, 0, 6, 0]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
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
    crate::progression::grant_civic(&mut w, c, CivicKind::Nationalism);
    let pair =
        |s: &GameState| [HighIndustry, LowFaith].map(|k| s.diplomacy().opinion(c, b, k).value);
    assert_eq!(pair(w.state()), [6, 0]);
    opinion::start(&mut w, c);
    assert_eq!(pair(w.state()), [6, -6]);
}

#[test]
fn civic_happiness_samples_existing_cities_and_capped_traits_stay_out() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    crate::progression::grant_civic(&mut w, b, CivicKind::Nationalism);
    assert_eq!(w.state().diplomacy().opinion(b, a, HighHappiness).value, 6);
    w.player_mut(c)
        .unwrap()
        .set_pending_civic_agenda(Some(FunLoving));
    crate::progression::grant_civic(&mut w, c, CivicKind::Nationalism);
    assert_eq!(w.state().players().get(c).unwrap().civic_agenda, None);
}

#[test]
fn identified_human_draws_once_on_nationalism() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(2);
    w.player_mut(a).unwrap().set_leader(Some(Leader::MansaMusa));
    w.player_mut(a)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
    let seed = w.state().rng().gameplay.seed();
    crate::progression::grant_civic(&mut w, a, CivicKind::Nationalism);
    let chosen = w.state().players().get(a).unwrap().civic_agenda.unwrap();
    assert!(c6_rules::RandomAgenda::NATIONALISM.contains(&chosen));
    assert_ne!(chosen, MoneyGrubber);
    let after = w.state().rng().gameplay.seed();
    assert_ne!(seed, after);
    crate::progression::grant_civic(&mut w, a, CivicKind::Nationalism);
    assert_eq!(after, w.state().rng().gameplay.seed());
}

#[test]
fn advocate_samples_awards_at_creation_and_both_agenda_slots() {
    use crate::progression::great_people::free_person;
    use c6_rules::GreatPersonClass::*;
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [a, b, c] = [0, 1, 2].map(PlayerId::new);
    found(&mut w, a, 65);
    found(&mut w, b, 75);
    found(&mut w, c, 85);
    w.player_mut(a)
        .unwrap()
        .set_opening_agenda(Some(GreatPersonAdvocate));
    w.set_turn(1);
    w.set_met(a, b);
    let scores = |s: &GameState| {
        [(a, b), (b, a)].map(|(owner, other)| {
            [GreatPeopleLeading, GreatPeopleLagging]
                .map(|k| s.diplomacy().opinion(owner, other, k).value)
        })
    };
    w.set_turn(10);
    opinion::start(&mut w, a);
    assert!(free_person(&mut w, b, Writer));
    w.set_turn(11);
    assert!(free_person(&mut w, b, Scientist));
    assert_eq!(scores(w.state()), [[0, 0], [0, 0]]);
    opinion::start(&mut w, a);
    assert_eq!(scores(w.state()), [[-6, 0], [0, 0]]);
    w.player_mut(b)
        .unwrap()
        .set_pending_civic_agenda(Some(GreatPersonAdvocate));
    crate::progression::grant_civic(&mut w, b, CivicKind::Nationalism);
    assert_eq!(scores(w.state()), [[-6, 0], [0, 6]]);
    assert!(free_person(&mut w, a, Engineer));
    assert_eq!(scores(w.state()), [[0, 0], [0, 0]]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    assert!(free_person(&mut w, c, Merchant));
    assert_eq!(scores(w.state()), [[0, 0], [0, 0]]);
    assert!(free_person(&mut w, b, General));
    assert_eq!(scores(w.state()), [[-6, 0], [0, 6]]);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(a, c, GreatPeopleLeading)
            .value,
        0
    );
}

#[test]
fn district_threshold_updates_on_subject_events_while_babylon_waits_for_activation() {
    use agendas::districts::start;
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, b, n] = [0, 1, 2].map(PlayerId::new);
    w.player_mut(b).unwrap().set_leader(Some(Leader::Hammurabi));
    w.player_mut(b).unwrap().set_civic_agenda(Some(Turtler));
    w.player_mut(n).unwrap().set_leader(Some(Leader::Amanitore));
    let c = found(&mut w, m, 65);
    found(&mut w, b, 75);
    crate::progression::religion::benefits::change_population(&mut w, c, 7);
    w.set_turn(10);
    for id in [n, b] {
        w.set_met(id, m);
    }
    let scores = |w: &WorldMut<'_>| {
        [
            (b, DistrictSpread),
            (b, TurtlerPeaceful),
            (b, TurtlerConquest),
            (n, DistrictsLeading),
            (n, DistrictsLagging),
        ]
        .map(|(id, k)| w.state().diplomacy().opinion(id, m, k).value)
    };
    w.set_turn(39);
    for id in [n, b] {
        start(&mut w, id);
    }
    assert_eq!(scores(&w), [0; 5]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(40);
    for id in [n, b] {
        start(&mut w, id);
    }
    assert_eq!(scores(&w), [-10, 4, 0, 0, -8]);
    w.edit_city(c, |city| city.original_owner = n);
    for (kind, plot) in [
        (DistrictKind::Campus, 66),
        (DistrictKind::HolySite, 64),
        (DistrictKind::CommercialHub, 95),
    ] {
        let plot = PlotId::new(plot);
        w.transfer_territory(c, plot);
        complete(&mut w, c, ProductionItem::District { kind, plot });
    }
    assert_eq!(scores(&w), [-10, 4, 0, 8, 0]);
    w.edit_city(c, |city| city.engineers.districts = 3);
    complete(&mut w, c, ProductionItem::Building(BuildingKind::Monument));
    w.set_turn(41);
    for id in [n, b] {
        start(&mut w, id);
    }
    assert_eq!(scores(&w), [-15, 0, -6, 8, 0]);
    crate::progression::religion::benefits::change_population(&mut w, c, 8);
    assert_eq!(scores(&w), [-15, 0, -6, 0, -8]);
}

fn submitted_districts() -> (Value, GameState) {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, b, n] = [0, 1, 7].map(PlayerId::new);
    let last = pair["turns"].as_array().unwrap().last().unwrap();
    assert_eq!(last["turn"], 243);
    w.player_mut(m)
        .unwrap()
        .unique_districts_mut()
        .insert(super::super::republic::hub().index());
    w.player_mut(b).unwrap().set_leader(Some(Leader::Hammurabi));
    w.player_mut(b).unwrap().set_civic_agenda(Some(Turtler));
    w.player_mut(n).unwrap().set_leader(Some(Leader::Amanitore));
    found(&mut w, b, 1358);
    for id in [b, n] {
        w.set_met(id, m);
    }
    let mut possible = 0;
    for (j, city) in pair["cities"].as_array().unwrap().iter().enumerate() {
        assert_eq!(city["id"], last["roster"][j]);
        let id = found(&mut w, m, num(&city["plot"]));
        let pop = num(&last["population"][j]) as u16;
        w.edit_city(id, |c| {
            c.population = pop;
            if city["plot"] == 3649 {
                c.original_owner = PlayerId::new(3);
            }
        });
        let c = w.state().cities().get(id).unwrap();
        possible += economy::district_capacity(r, w.state(), c).limit;
        let center = *w.state().districts().get(c.districts[0]).unwrap();
        for d in pair["end"]["sites"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["city"] == city["id"] && d["complete"] == true)
        {
            let key = match d["type"].as_str().unwrap() {
                "DISTRICT_CITY_CENTER" | "DISTRICT_WONDER" => continue,
                "DISTRICT_THEATER" => "theater_square",
                name => name.strip_prefix("DISTRICT_").unwrap(),
            };
            let kind = r
                .districts
                .iter()
                .find(|def| def.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            let plot = PlotId::new(num(&d["plot"]));
            w.insert_district(crate::state::District {
                city: id,
                kind,
                plot,
                ..center
            });
        }
        for wonder in city["wonders"].as_array().unwrap() {
            let key = wonder["type"]
                .as_str()
                .unwrap()
                .strip_prefix("BUILDING_")
                .unwrap();
            let kind = r
                .wonders
                .iter()
                .find(|def| def.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            w.complete_wonder(kind, id, PlotId::new(num(&wonder["plot"])));
        }
    }
    assert_eq!(possible, 65);
    let counts = crate::lifecycle::live_score(r, w.state(), m);
    assert_eq!(
        (counts.cities, counts.specialty_districts, counts.wonders),
        (17, 76, 6)
    );
    (pair, s)
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_district_opinions() {
    let (_, mut s) = submitted_districts();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, b, n] = [0, 1, 7].map(PlayerId::new);
    // End-state sensitivity check, supplying contact and the last
    // structure event without asserting the original activation dates.
    w.set_turn(243);
    agendas::districts::changed(&mut w, m);
    for id in [b, n] {
        agendas::districts::start(&mut w, id);
    }
    for (owner, kind, value) in [
        (b, DistrictSpread, 15),
        (b, TurtlerPeaceful, 4),
        (n, DistrictsLeading, 8),
    ] {
        assert_eq!(w.state().diplomacy().opinion(owner, m, kind).value, value);
    }
}

#[test]
fn turtler_attaches_without_resampling_the_historical_agenda() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [b, m] = [0, 1].map(PlayerId::new);
    w.player_mut(b).unwrap().set_leader(Some(Leader::Hammurabi));
    w.player_mut(b)
        .unwrap()
        .set_pending_civic_agenda(Some(Turtler));
    found(&mut w, b, 65);
    let city = found(&mut w, m, 75);
    w.set_turn(1);
    w.set_met(b, m);
    w.set_turn(31);
    agendas::districts::start(&mut w, b);
    crate::progression::religion::benefits::change_population(&mut w, city, 7);
    crate::progression::grant_civic(&mut w, b, CivicKind::Nationalism);
    let scores = |s: &GameState| {
        [TurtlerPeaceful, DistrictSpread].map(|kind| s.diplomacy().opinion(b, m, kind).value)
    };
    assert_eq!(scores(w.state()), [4, -3]);
    w.set_turn(32);
    agendas::districts::start(&mut w, b);
    assert_eq!(scores(w.state()), [4, -10]);
}
