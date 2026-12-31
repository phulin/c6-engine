use super::*;
use crate::state::diplomacy::{Deal, OpinionScore, Payment, PromiseKind, Terms};
use c6_rules::{
    Alliance as Pact,
    modifier::opinion::Opinion::{self, *},
};
use diplomacy::{opinion, statements};

fn pair() -> GameState {
    let mut s = duel();
    s.world_mut(&mut crate::SimRuntime::setup())
        .set_met(ROME, CHINA);
    s
}
fn tick(w: &mut WorldMut<'_>, id: PlayerId) {
    statements::start(w, id);
    opinion::start(w, id);
    statements::settle(w, id);
}
fn score(w: &WorldMut<'_>, kind: Opinion) -> OpinionScore {
    w.state().diplomacy().opinion(CHINA, ROME, kind)
}
fn save(s: &GameState) -> GameState {
    let saved = serde_json::to_vec(s).unwrap();
    let state: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state).snapshot()
}

#[test]
fn independent_access_and_treaty_expiry_with_reactivation() {
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let deal = |terms| Deal {
        from: ROME,
        to: CHINA,
        active: true,
        terms,
        expires: 30,
    };
    let borders = deal(Terms {
        give: Payment {
            open_borders: true,
            ..Default::default()
        },
        ..Default::default()
    });
    w.add_deal(borders.clone());
    assert_eq!(score(&w, OpenBorders).value, 3);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(ROME, CHINA, OpenBorders)
            .value,
        0
    );
    w.add_deal(deal(Terms {
        friendship: true,
        ..Default::default()
    }));
    let pact = deal(Terms {
        alliance: Some(Pact::Economic),
        ..Default::default()
    });
    w.add_deal(pact.clone());
    assert_eq!(score(&w, Opinion::Alliance).value, 0);
    assert_eq!(score(&w, DefensivePact).value, 9);
    opinion::start(&mut w, ROME);
    assert_eq!(score(&w, DefensivePact).value, 0);
    w.remove_deal(1);
    w.remove_deal(0);
    for _ in 0..26 {
        tick(&mut w, CHINA);
    }
    assert_eq!(score(&w, OpenBorders).value, 3);
    assert_eq!(score(&w, Peace).value, 0);
    assert_eq!(score(&w, Friendship).value, 9);
    assert_eq!(score(&w, Opinion::Alliance).value, 18);
    w.add_deal(borders);
    w.remove_deal(0);
    assert!(score(&w, Friendship).active);
    opinion::start(&mut w, ROME);
    assert_eq!(score(&w, OpenBorders).value, 3);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(ROME, CHINA, OpenBorders)
            .value,
        0
    );
    assert!(!score(&w, Friendship).active);
    for _ in 0..9 {
        tick(&mut w, CHINA);
    }
    let mut s = save(w.state());
    let mut w = s.world_mut(&mut context);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Friendship).value, 8);
    assert_eq!(score(&w, Opinion::Alliance).value, 17);
    assert_eq!(
        w.state().diplomacy().opinion(ROME, CHINA, Friendship).value,
        9
    );
    w.add_deal(pact);
    opinion::start(&mut w, ROME);
    assert_eq!(
        score(&w, Opinion::Alliance),
        OpinionScore {
            value: 18,
            active: true,
            turns_since_change: 0
        }
    );
    // Rome's score never dropped below its initial value. Reapplication
    // therefore skips Activate on that side alone.
    assert!(
        !w.state()
            .diplomacy()
            .opinion(ROME, CHINA, Friendship)
            .active
    );
}

#[test]
fn denouncement_war_and_peace_use_the_holders_signed_balance() {
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    statements::denounce(&mut w, ROME, CHINA);
    assert_eq!(score(&w, Denounced).value, -9);
    assert_eq!(
        w.state().diplomacy().opinion(ROME, CHINA, Denounced).value,
        0
    );
    assert_eq!(score(&w, Grievances).value, 0);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Grievances).value, -5);
    w.add_grievances(CHINA, ROME, 16);
    w.set_war(ROME, CHINA, true);
    assert!(
        w.state()
            .diplomacy()
            .get(ROME, CHINA)
            .history
            .denounced_on
            .is_none()
    );
    assert!(score(&w, Denounced).active);
    for _ in 0..10 {
        tick(&mut w, CHINA);
    }
    assert_eq!(score(&w, Denounced).value, -9);
    assert_eq!(score(&w, Grievances).value, -1);
    w.add_grievances(ROME, CHINA, 400);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Grievances).value, -60);
    w.set_occupation_claim(ROME, CHINA, true);
    w.set_war(ROME, CHINA, false);
    assert_eq!(score(&w, Occupation).value, -18);
    w.set_occupation_claim(ROME, CHINA, false);
    assert_eq!(score(&w, Occupation).value, 0);
    w.add_grievances(CHINA, ROME, 420);
    tick(&mut w, CHINA);
    tick(&mut w, ROME);
    assert_eq!(score(&w, Grievances).value, 0);
    assert_eq!(
        w.state().diplomacy().opinion(ROME, CHINA, Grievances).value,
        -2
    );
}

#[test]
fn promise_refusal_and_breach_use_grievances_while_each_incursion_ages_separately() {
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);

    w.set_turn(2);
    w.set_diplomatic_favor(CHINA, 60);
    for (kind, accepted) in [
        (PromiseKind::Settlement, false),
        (PromiseKind::Excavation, true),
    ] {
        statements::incursion(&mut w, CHINA, ROME, kind);
        statements::request(kind, &mut w, CHINA, ROME);

        statements::answer(kind, &mut w, ROME, CHINA, accepted);
    }
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Grievances).value, -5);
    assert_eq!(score(&w, SettledNearby).value, -3);
    assert_eq!(score(&w, Archaeology).value, -5);
    w.set_turn(5);
    for kind in [PromiseKind::Settlement, PromiseKind::Excavation] {
        statements::incursion(&mut w, CHINA, ROME, kind);
    }
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Grievances).value, -30);
    assert_eq!(score(&w, SettledNearby).value, -6);
    assert_eq!(score(&w, Archaeology).value, -10);
    let mut s = save(w.state());
    let mut w = s.world_mut(&mut context);
    // The turn-two incursion expires at age 51 before this turn's opinion sample.
    w.set_turn(52);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, SettledNearby).value, -6);
    w.set_turn(53);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, SettledNearby).value, -3);
    assert_eq!(score(&w, Archaeology).value, -5);
    w.set_turn(56);
    tick(&mut w, CHINA);
    w.set_turn(57);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, SettledNearby).value, 0);
    assert_eq!(score(&w, Archaeology).value, 0);
}

#[test]
fn spy_incidents_accumulate_and_recover_only_on_host_turns() {
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(4);
    statements::detected(&mut w, CHINA, ROME);
    statements::detected(&mut w, CHINA, ROME);
    assert_eq!(score(&w, Espionage).value, -10);
    for _ in 0..14 {
        tick(&mut w, CHINA);
        tick(&mut w, ROME);
    }
    assert_eq!(score(&w, Espionage).value, -10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Espionage).value, -9);
    w.set_war(ROME, CHINA, true);
    statements::detected(&mut w, CHINA, ROME);
    assert_eq!(score(&w, Espionage).value, -9);
}

#[test]
fn hostile_emergency_and_city_losses_have_distinct_clocks() {
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_emergency_access(ROME, CHINA, true);
    w.set_joint_emergency_opinion(ROME, CHINA, true);
    assert_eq!(score(&w, SharedEmergency).value, 4);
    assert_eq!(score(&w, OpenBorders).value, 3);
    w.set_emergency_access(ROME, CHINA, false);
    w.set_joint_emergency_opinion(ROME, CHINA, false);
    assert_eq!(score(&w, OpenBorders).value, 0);
    opinion::incident(&mut w, CHINA, ROME, RazedCity);
    opinion::incident(&mut w, CHINA, ROME, CultureBomb);
    for _ in 0..20 {
        tick(&mut w, CHINA);
    }
    assert_eq!(score(&w, SharedEmergency).value, 1);
    assert_eq!(score(&w, CultureBomb).value, -8);
    assert_eq!(score(&w, RazedCity).value, -19);
    let mut s = save(w.state());
    let mut w = s.world_mut(&mut context);
    opinion::incident(&mut w, CHINA, ROME, RazedCity);
    assert_eq!(score(&w, RazedCity).value, -19);
    assert_eq!(
        w.state().diplomacy().get(ROME, CHINA).history.cities_razed,
        2
    );
    opinion::incident(&mut w, CHINA, ROME, LiberatedCity);
    for _ in 0..20 {
        tick(&mut w, CHINA);
    }
    assert_eq!(score(&w, LiberatedCity).value, 20);
    assert_eq!(score(&w, SharedEmergency).value, 0);
}

#[test]
fn notice_ends_on_issuer_activation_but_recovers_on_recipient_activations() {
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(3);
    statements::denounce(&mut w, ROME, CHINA);
    w.set_turn(33);
    tick(&mut w, ROME);
    assert!(score(&w, Denounced).active);
    w.set_turn(34);
    tick(&mut w, ROME);
    assert!(!score(&w, Denounced).active);
    for _ in 0..10 {
        tick(&mut w, CHINA);
    }
    assert_eq!(score(&w, Denounced).value, -8);
    statements::denounce(&mut w, ROME, CHINA);
    assert_eq!(score(&w, Denounced).value, -9);
    assert!(score(&w, Denounced).active);
}

#[test]
fn iron_crown_tracks_wars_and_patronage_after_ten_turns() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    let minor = PlayerId::new(2);
    w.set_leader(CHINA, Some(Leader::Frederick));
    let met = w.state().diplomacy().get(CHINA, ROME).met_turn;
    w.set_turn(met + 9);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, UninvolvedMinors).value, 0);
    w.set_turn(met + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, UninvolvedMinors).value, 12);
    diplomacy::apply_declare_war(&mut w, ROME, minor);
    assert_eq!(score(&w, InvolvedMinors).value, -5);
    diplomacy::apply_make_peace(&mut w, ROME, minor);
    assert_eq!(score(&w, UninvolvedMinors).value, 12);
    diplomacy::influence::grant(&mut w, ROME, minor, 5);
    assert_eq!(score(&w, UninvolvedMinors).value, 0);
    assert_eq!(score(&w, InvolvedMinors).value, -5);
}

#[test]
fn delian_league_requires_more_than_half_the_observers_envoys() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    let minor = PlayerId::new(2);
    w.set_leader(CHINA, Some(Leader::Pericles));
    w.add_envoys(CHINA, minor, 4);
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, NoEnvoyCompetition).value, 12);
    diplomacy::influence::grant(&mut w, ROME, minor, 2);
    assert_eq!(score(&w, NoEnvoyCompetition).value, 0);
    assert_eq!(score(&w, EnvoyCompetition).value, 0);
    diplomacy::influence::grant(&mut w, ROME, minor, 1);
    assert_eq!(score(&w, EnvoyCompetition).value, -6);
}

#[test]
fn historical_and_random_yield_comparisons_use_distinct_city_totals_and_weights() {
    use c6_rules::RandomAgenda;
    for (leader, agenda, first, second) in [
        (
            Leader::Jadwiga,
            RandomAgenda::Technophile,
            SaintHigh,
            LowScience,
        ),
        (
            Leader::Seondeok,
            RandomAgenda::Cultured,
            CheomseongdaeLow,
            HighCulture,
        ),
    ] {
        let mut s = pair();
        let mut rt = SimRuntime::setup();
        let mut w = s.world_mut(&mut rt);
        w.set_leader(CHINA, Some(leader));
        w.set_civic_agenda(CHINA, Some(agenda));
        w.set_agenda_yields(CHINA, [0, 0, 10 * 256, 0]);
        w.set_agenda_yields(ROME, [0, 10 * 256, 0, 10 * 256]);
        let met = w.state().diplomacy().get(CHINA, ROME).met_turn;
        w.set_turn(met + 29);
        tick(&mut w, CHINA);
        assert_eq!((score(&w, first).value, score(&w, second).value), (0, 0));
        w.set_turn(met + 30);
        tick(&mut w, CHINA);
        let sign = if leader == Leader::Jadwiga { 1 } else { -1 };
        assert_eq!(
            (score(&w, first).value, score(&w, second).value),
            (8 * sign, -6 * sign)
        );
    }
}

#[test]
fn peter_and_wonder_advocate_resample_only_the_completed_comparison() {
    use c6_core::{TechKind, WonderKind};
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Peter));
    w.set_civic_agenda(CHINA, Some(c6_rules::RandomAgenda::WonderAdvocate));
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    for tech in [TechKind::Pottery, TechKind::Mining, TechKind::Writing] {
        crate::progression::grant_technology(&mut w, ROME, tech);
    }
    assert_eq!(score(&w, ProgressLeading).value, 7);
    let city = capital(w.state(), ROME);
    let c = w.state().cities().get(city).unwrap();
    let plot = c.territory.iter().copied().find(|&p| p != c.plot).unwrap();
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::Wonder {
            kind: WonderKind::Oracle,
            plot,
        },
    );
    assert_eq!(score(&w, WondersLeading).value, -6);
    crate::progression::grant_technology(&mut w, CHINA, TechKind::Mining);
    assert_eq!(score(&w, ProgressLeading).value, 0);
    assert_eq!(score(&w, WondersLeading).value, -6);
}

#[test]
fn trajan_counts_territory_and_cleopatra_excludes_gold_when_ranking_strength() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Cleopatra));
    let city = capital(w.state(), ROME);
    economy::borders::acquire(&mut w, city, 4);
    w.set_military_strengths(ROME, 100, 0, 0, 60, 60);
    w.set_military_strengths(CHINA, 90, 0, 0, 90, 90);
    let met = w.state().diplomacy().get(CHINA, ROME).met_turn;
    w.set_turn(met + 10);
    for actor in [ROME, CHINA] {
        diplomacy::agendas::strength::start(&mut w, actor);
    }
    // In a duel nobody qualifies for the upper quartile. Second place
    // incurs the bottom-rank penalty in addition to the relative penalty.
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(ROME, CHINA, OptimusPrinceps)
            .value,
        -13
    );
    assert_eq!(score(&w, QueenOfNile).value, -13);
    w.set_military_strengths(ROME, 150, 0, 0, 120, 120);
    diplomacy::agendas::strength::start(&mut w, CHINA);
    assert_eq!(score(&w, QueenOfNile).value, 5);
}

#[test]
fn active_agendas_accumulate_on_owner_turns_and_clear_on_expiry() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Chandragupta));
    w.set_leader(ROME, Some(Leader::Tomyris));
    w.set_turn(w.state().turn() + 10);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        active: true,
        terms: Terms {
            friendship: true,
            ..Default::default()
        },
        expires: 30,
    });
    for _ in 0..10 {
        tick(&mut w, CHINA);
    }
    let friendship = |w: &WorldMut<'_>| {
        w.state()
            .diplomacy()
            .opinion(ROME, CHINA, TomyrisFriend)
            .value
    };
    assert_eq!(score(&w, MauryaDistant).value, 7);
    assert_eq!(friendship(&w), 1);
    for _ in 0..10 {
        tick(&mut w, ROME);
    }
    assert_eq!(friendship(&w), 2);
    w.remove_deal(0);
    tick(&mut w, CHINA);
    assert_eq!(friendship(&w), 0);
}

#[test]
fn tomyris_surprise_war_penalty_decays_only_after_peace() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Tomyris));
    diplomacy::apply_declare_war(&mut w, ROME, CHINA);
    for _ in 0..10 {
        w.advance_opinions(CHINA);
    }
    assert_eq!(score(&w, TomyrisSurpriseWar).value, -10);
    diplomacy::apply_make_peace(&mut w, ROME, CHINA);
    for _ in 0..10 {
        w.advance_opinions(CHINA);
    }
    assert_eq!(score(&w, TomyrisSurpriseWar).value, -9);
}

#[test]
fn tamar_uses_her_unlocked_wall_types_and_counts_the_subjects_buildings() {
    use c6_core::TechKind;
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Tamar));
    w.grant_tech(CHINA, TechKind::Masonry);
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, LowWalls).value, -8);
    let city = capital(w.state(), ROME);
    economy::create_building(&mut w, city, BuildingKind::AncientWalls);
    assert_eq!(score(&w, LowWalls).value, 0);
    assert_eq!(score(&w, HighWalls).value, 8);
}

#[test]
fn shaka_checks_nationalism_before_comparing_land_formations() {
    use c6_rules::MilitaryFormation::*;
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Shaka));
    w.set_turn(w.state().turn() + 10);
    let warrior = |id| {
        w.state()
            .players()
            .get(id)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&u| w.unit(u).kind == UnitKind::Warrior)
            .unwrap()
    };
    let (a, b) = (warrior(CHINA), warrior(ROME));
    w.set_unit_formation(a, Corps);
    diplomacy::agendas::strength::start(&mut w, CHINA);
    assert_eq!(score(&w, HornChestLoins).value, -3);
    w.grant_civic(ROME, c6_core::CivicKind::Nationalism);
    diplomacy::agendas::strength::start(&mut w, CHINA);
    assert_eq!(score(&w, HornChestLoins).value, -7);
    w.set_unit_formation(b, Army);
    diplomacy::agendas::strength::start(&mut w, CHINA);
    assert_eq!(score(&w, HornChestLoins).value, 6);
}

#[test]
fn menelik_only_scores_known_cities_and_counts_third_adjacent_hill() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::MenelikII));
    let a = w
        .state()
        .cities()
        .get(capital(w.state(), ROME))
        .unwrap()
        .plot;
    let b = c6_core::PlotId::new(16 * 44 + 10);
    let settler = spawn_unit(&mut w, ROME, UnitKind::Settler, b, None);
    lifecycle::apply_found_city(&mut w, ROME, settler, b, String::new());
    for p in [a, b] {
        w.set_terrain(p, c6_rules::Terrain::Plains, true);
    }
    w.set_remembered_plot(CHINA, b, Default::default());
    for (p, expected) in [(a, 0), (b, -6)] {
        let m = visibility::snapshot_plot_for_player(w.state(), CHINA, p);
        w.set_plot_discovered(CHINA, p, true);
        w.set_remembered_plot(CHINA, p, m);
        tick(&mut w, CHINA);
        assert_eq!(score(&w, EthiopianHighlands).value, expected);
    }
    w.set_terrain(b, c6_rules::Terrain::Plains, false);
    let ring = w.state().board().geometry().neighbors_raw(b);
    for (i, p) in ring.into_iter().enumerate() {
        w.set_terrain(p, c6_rules::Terrain::Plains, i < 2);
    }
    tick(&mut w, CHINA);
    assert_eq!(score(&w, EthiopianHighlands).value, 0);
    w.set_terrain(ring[2], c6_rules::Terrain::Plains, true);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, EthiopianHighlands).value, -6);
}

#[test]
fn matthias_ranks_levy_costs_but_laurier_rewards_any_participation() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    let met = w.state().diplomacy().get(CHINA, ROME).met_turn;
    w.set_turn(met + 10);
    w.add_gold_spent_levying(CHINA, 80);
    w.increment_emergencies_joined(CHINA);
    w.increment_emergencies_joined(CHINA);
    for (leader, kind, value) in [
        (Leader::Matthias, RavenBanner, -8),
        (Leader::Laurier, CanadianExpeditionary, 8),
    ] {
        w.set_leader(CHINA, Some(leader));
        diplomacy::agendas::strength::start(&mut w, CHINA);
        assert_eq!(score(&w, kind).value, -8);
        if leader == Leader::Matthias {
            w.add_gold_spent_levying(ROME, 40);
        } else {
            w.increment_emergencies_joined(ROME);
        }
        diplomacy::agendas::strength::start(&mut w, CHINA);
        assert_eq!(score(&w, kind).value, value);
    }
}

#[test]
fn war_agendas_distinguish_receiving_war_declaring_it_and_surprise() {
    use crate::state::diplomacy::WarCause;
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    let met = w.state().diplomacy().get(CHINA, ROME).met_turn;
    w.set_turn(met + 10);
    w.set_leader(CHINA, Some(Leader::Alexander));
    w.begin_war(CHINA, ROME, WarCause::Formal);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, ShortLifeGlory).value, 5);
    w.end_war(CHINA, ROME, false);
    w.set_turn(met + 50);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, ShortLifeGlory).value, -7);
    w.begin_war(ROME, CHINA, WarCause::Surprise);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, ShortLifeGlory).value, 6);
    w.set_leader(CHINA, Some(Leader::Cyrus));
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Opportunist).value, 16);
    w.end_war(ROME, CHINA, false);
    w.set_turn(met + 53);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Opportunist).value, 15);
    w.begin_war(ROME, CHINA, WarCause::Surprise);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Opportunist).value, 17);
    w.set_leader(CHINA, Some(Leader::LadyTrieu));
    tick(&mut w, CHINA);
    assert_eq!(score(&w, TrieuDefender).value, -1);
    for _ in 0..5 {
        w.advance_opinions(CHINA);
    }
    assert_eq!(score(&w, TrieuDefender).value, -2);
    w.end_war(ROME, CHINA, false);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, TrieuDefender).value, 1);
}

#[test]
fn curtin_distinguishes_occupation_from_liberation_of_a_known_minor() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    let minor = PlayerId::new(2);
    w.set_leader(CHINA, Some(Leader::JohnCurtin));
    w.set_met(CHINA, minor);
    let city = capital(w.state(), ROME);
    w.set_city_owner_before_occupation(city, Some(minor));
    w.set_city_occupied(city, true);
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, CurtinOccupation).value, -2);
    w.set_war(CHINA, minor, true);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, CurtinOccupation).value, 0);
    opinion::incident(&mut w, CHINA, ROME, LiberatedCity);
    assert_eq!(score(&w, CurtinLiberation).value, 0);
    opinion::incident(&mut w, minor, ROME, LiberatedCity);
    assert_eq!(score(&w, CurtinLiberation).value, 15);
}

#[test]
fn roosevelt_checks_continent_attacks_on_declaration_and_peace_on_settlement() {
    use crate::state::diplomacy::WarCause;
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::TeddyRoosevelt));
    for owner in [ROME, CHINA] {
        let city = capital(w.state(), owner);
        let plot = w.state().cities().get(city).unwrap().plot;
        w.set_continent(plot, 1);
        w.relocate_original_capital(owner, city);
    }
    w.begin_war(ROME, CHINA, WarCause::Formal);
    assert_eq!(score(&w, ContinentAttacked).value, -12);
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, ContinentPeaceful).value, 0);
    w.end_war(ROME, CHINA, false);
    assert_eq!(score(&w, ContinentPeaceful).value, 8);
    w.begin_war(ROME, CHINA, WarCause::Emergency);
    assert_eq!(score(&w, ContinentAttacked).value, 0);
}

#[test]
fn scotland_checks_the_subjects_neighboring_cities_when_war_changes() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::RobertTheBruce));
    let c = w
        .state()
        .cities()
        .get(capital(w.state(), CHINA))
        .unwrap()
        .plot;
    for _ in 0..2 {
        let b = w.state().board();
        let site = b
            .geometry()
            .neighborhood(c, 10)
            .find(|&p| {
                b.is_passable_land(p)
                    && b.owner(p).is_none()
                    && w.state()
                        .cities()
                        .iter()
                        .all(|(_, city)| b.geometry().distance(city.plot, p) >= 4)
            })
            .unwrap();
        let unit = spawn_unit(&mut w, ROME, UnitKind::Settler, site, None);
        lifecycle::apply_found_city(&mut w, ROME, unit, site, String::new());
    }
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, NeighborPeace).value, 2);
    w.set_war(CHINA, ROME, true);
    assert_eq!(score(&w, NeighborPeace).value, 0);
    for _ in 0..3 {
        w.advance_opinions(CHINA);
    }
    assert_eq!(score(&w, NeighborWar).value, -3);
    w.set_war(CHINA, ROME, false);
    assert_eq!(score(&w, NeighborWar).value, 0);
    assert_eq!(score(&w, NeighborPeace).value, 2);
}

#[test]
fn montezuma_samples_available_luxuries_on_improvement_changes() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Montezuma));
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, NoDesiredLuxury).value, 12);
    let city = capital(w.state(), ROME);
    let site = w
        .state()
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| w.state().board().is_passable_land(p) && w.state().city_at_plot(p).is_none())
        .unwrap();
    w.set_resource(site, ResourceKind::Wine);
    w.set_improvement(site, ImprovementKind::Plantation);
    assert_eq!(score(&w, DesiredLuxury).value, -6);
    w.set_improvement_pillaged(site, true);
    assert_eq!(score(&w, NoDesiredLuxury).value, 12);
    w.set_improvement_pillaged(site, false);
    assert_eq!(score(&w, DesiredLuxury).value, -6);
    w.add_free_luxury(CHINA, ResourceKind::Wine, 1);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, DesiredLuxury).value, -6);
    w.remove_improvement(site);
    assert_eq!(score(&w, NoDesiredLuxury).value, 12);
}

#[test]
fn gorgo_fades_the_long_war_bonus_and_each_paid_peace_separately() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Gorgo));
    let start = w.state().turn();
    w.set_war(CHINA, ROME, true);
    w.set_turn(start + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, WithYourShield).value, 0);
    w.set_turn(start + 11);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, WithYourShield).value, 6);
    w.set_war(CHINA, ROME, false);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, WithYourShield).value, 5);
    w.record_paid_peace(ROME);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, WithYourShield).value, -3);
    w.set_turn(start + 26);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, WithYourShield).value, -8);
    w.set_turn(start + 41);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, WithYourShield).value, -4);
}

#[test]
fn gandhi_keeps_the_occupation_trigger_after_peace_and_excludes_his_own_grievances() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Gandhi));
    w.set_war(ROME, CHINA, true);
    assert_eq!(score(&w, Warmonger).value, -8);
    w.set_occupation_claim(ROME, CHINA, true);
    w.set_war(ROME, CHINA, false);
    assert_eq!(score(&w, Warmonger).value, -8);
    w.set_occupation_claim(ROME, CHINA, false);
    assert_eq!(score(&w, Warmonger).value, 0);
    w.add_grievances(ROME, CHINA, 100);
    w.set_turn(w.state().turn() + 10);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, Peacekeeper).value, 5);
}

#[test]
fn kupe_uses_the_public_environment_ranking_after_ten_turns() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Kupe));
    let mut req = w.state().diplomacy().requirements(CHINA, ROME);
    req.feature_removals = 1;
    w.set_requirements(CHINA, ROME, req);
    let met = w.state().diplomacy().get(CHINA, ROME).met_turn;
    for (elapsed, expected) in [(9, 0), (10, -8)] {
        w.set_turn(met + elapsed);
        diplomacy::agendas::environment::start(&mut w, CHINA);
        assert_eq!(score(&w, Kaitiakitanga).value, expected);
        assert_eq!(score(&w, Environment).value, 0);
    }
}

#[test]
fn ideologue_scales_own_intolerance_and_separately_scores_government_after_contact() {
    use c6_core::GovernmentKind::*;
    let mut s = pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_civic_agenda(CHINA, Some(c6_rules::RandomAgenda::Ideologue));
    w.set_government(CHINA, Fascism);
    w.set_government(ROME, Communism);
    opinion::governments(&mut w, CHINA, ROME);
    assert_eq!(score(&w, DifferentGovernment).value, -86);
    assert_eq!(
        w.state()
            .diplomacy()
            .opinion(ROME, CHINA, DifferentGovernment)
            .value,
        -86
    );
    tick(&mut w, CHINA);
    assert!(!score(&w, IdeologueDifferent).active);
    w.set_turn(w.state().turn() + 30);
    tick(&mut w, CHINA);
    assert_eq!(score(&w, IdeologueDifferent).value, -6);
    assert!(
        !w.state()
            .diplomacy()
            .opinion(ROME, CHINA, IdeologueDifferent)
            .active
    );
    w.set_government(ROME, Fascism);
    opinion::governments(&mut w, CHINA, ROME);
    assert_eq!(score(&w, SameGovernment).value, 40);
    assert_eq!(score(&w, IdeologueSame).value, 6);
    assert!(!score(&w, IdeologueDifferent).active);
    w.set_government(CHINA, Autocracy);
    w.set_government(ROME, ClassicalRepublic);
    opinion::governments(&mut w, CHINA, ROME);
    assert_eq!(score(&w, DifferentGovernment).value, 0);
}

#[test]
fn returning_liberator_gets_credit_for_a_known_minor_without_a_new_liberation() {
    let mut s = pair();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    let minor = PlayerId::new(2);
    opinion::incident(&mut w, minor, ROME, LiberatedCity);
    opinion::major_status_changed(&mut w, ROME);
    assert!(!score(&w, LiberatedCity).active);
    w.set_met(CHINA, minor);
    assert!(!score(&w, LiberatedCity).active);
    w.set_alive(ROME, false);
    opinion::major_status_changed(&mut w, ROME);
    assert!(!score(&w, LiberatedCity).active);
    w.revive(ROME);
    opinion::major_status_changed(&mut w, ROME);
    assert_eq!(score(&w, LiberatedCity).value, 20);
    let d = w.state().diplomacy();
    assert_eq!(d.get(ROME, CHINA).history.cities_liberated, 0);
    assert_eq!(d.requirements(CHINA, ROME).liberated_on, None);
}
