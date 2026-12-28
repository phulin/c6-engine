use super::*;
use c6_rules::{CityState, Dedication};
use c6_sim::progression::religion;
use c6_state::{
    Delta, Religion,
    quests::{Assignment, Quest},
};

fn register(w: &mut WorldMut<'_>, founder: PlayerId, holy_city: CityId) -> ReligionId {
    let i = stock_rules().1;
    w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: if founder == A {
            i.belief_tithe
        } else {
            belief("pilgrimage")
        },
        follower_belief: if founder == A {
            i.belief_choral_music
        } else {
            i.belief_work_ethic
        },
        worship: None,
        enhancer: None,
    })
}

#[test]
fn recovered_rome_precedes_ostia_for_prophet_founding_and_temple_purchases() {
    let (sim, rome, ostia, _) = start();
    let (r, i) = stock_rules();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.transfer_city(rome, B);
    w.transfer_city(rome, A);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.cities, [ostia, rome]);
    assert!(p.cities_in_slot_order().eq([rome, ostia]));
    w.edit_age(A, |age| {
        age.dedications
            .insert(Dedication::ExodusOfTheEvangelists as usize);
    });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let offer = sim.state().great_people().offer(Prophet).unwrap();
    issue(&mut sim, Command::GreatPerson(Order::Recruit(offer.person)));
    let prophet = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == i.great_prophet)
        .unwrap()
        .0;
    assert_eq!(
        sim.state().units().get(prophet).unwrap().plot,
        PlotId::new(741)
    );
    issue(
        &mut sim,
        Command::Religion(ReligionOrder::FoundPantheon {
            belief: i.belief_god_of_craftsmen,
        }),
    );
    step(&mut sim, prophet, 697);
    let mut saved = reload(&sim);
    let mut s = sim.snapshot();
    log.clear();
    let faith = religion::apply_found_religion(
        &mut s.world_mut(&mut log),
        A,
        prophet,
        rome,
        i.belief_tithe,
        i.belief_choral_music,
    );
    let mut changed = log
        .entries()
        .iter()
        .filter_map(|delta| match *delta {
            Delta::CityChanged { city } => Some(city),
            _ => None,
        })
        .collect::<Vec<_>>();
    changed.dedup();
    assert_eq!(changed, [rome, ostia]);
    let scores = log
        .entries()
        .iter()
        .filter_map(|delta| match *delta {
            Delta::EraScoreAwarded { points, .. } => Some(points),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(scores, [2, 2, 3]);
    for sim in [&mut sim, &mut saved] {
        issue(
            sim,
            Command::Religion(ReligionOrder::FoundReligion {
                prophet,
                founder_belief: i.belief_tithe,
                follower_belief: i.belief_choral_music,
            }),
        );
        assert_eq!(sim.state().religions().get(faith).unwrap().holy_city, rome);
        // Choral Music matches the Temple's intrinsic Faith. Both are
        // subject to Ostia's local amenity penalty.
        let output = economy::building_output(r, sim.state(), ostia, i.temple).unwrap();
        assert!(output.faith > 0);
        assert_eq!(output.culture, output.faith);
        for (kind, x) in [(i.missionary, 497), (i.apostle, 498)] {
            let id = buy(sim, ostia, kind);
            let unit = sim.state().units().get(id).unwrap();
            assert_eq!((unit.plot, unit.religion), (PlotId::new(x), Some(faith)));
        }
        assert!(
            economy::faith_purchase_cost_hundredths(r, sim.state(), ostia, i.missionary).is_err()
        );
    }
    assert_eq!(sim.state(), saved.state());
}

#[test]
fn combat_loss_reports_the_victor_only_if_removal_changed_the_vote() {
    let i = stock_rules().1;
    for (pressure, attributed) in [(0, false), (100, true), (400, false)] {
        let (mut sim, (attacker, city, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 20);
            let city = found(w, B, 11);
            let faith = register(w, A, home);
            let other = register(w, B, away);
            if pressure > 0 {
                w.edit_city(city, |c| c.add_religion_pressure(other, pressure));
            }
            let attacker = spawn(w, A, i.apostle, 7);
            let defender = spawn(w, B, i.missionary, 8);
            w.edit_unit(attacker, |u| u.religion = Some(faith));
            w.edit_unit(defender, |u| {
                u.religion = Some(other);
                u.hp = 1;
            });
            (attacker, city, faith)
        });
        let mut saved = reload(&sim);
        for sim in [&mut sim, &mut saved] {
            issue(
                sim,
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    mode: AttackMode::Theological,
                    plot: plot(8),
                }),
            );
            let s = sim.state();
            assert_eq!(
                s.cities().get(city).unwrap().majority_religion(),
                Some(faith)
            );
            assert_eq!(
                s.diplomacy().get(B, A).history.converted_on,
                attributed.then_some(s.turn())
            );
            assert!(s.diplomacy().get(A, B).history.converted_on.is_none());
            assert!(s.victory().is_none());
        }
        assert_eq!(sim.state(), saved.state());
    }
}

#[test]
fn religious_unity_precedes_quest_and_changes_pressure_during_a_single_source() {
    let (r, i) = stock_rules();
    let d = PlayerId::new(3);
    scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            let home = found(w, A, 1);
            let relay = found(w, A, 11);
            found(w, B, 22);
            let jerusalem = found(w, C, 15);
            let last = found(w, d, 19);
            w.player_mut(C)
                .unwrap()
                .set_city_state(Some(CityState::Jerusalem));
            w.set_met(A, C);
            w.add_envoys(A, C, 2);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                relay,
                ProductionItem::District {
                    kind: i.holy_site,
                    plot: plot(12),
                },
            );
            let faith = register(w, A, home);
            w.edit_religion(faith, |f| f.founder_belief = belief("religious_unity"));
            w.edit_city(relay, |c| c.found_religion(faith));
            w.edit_city(jerusalem, |c| c.add_religion_pressure(faith, 48));
            w.edit_quests(|q| {
                q.assign(Assignment {
                    actor: A,
                    minor: C,
                    objective: Quest::ConvertCapital(faith),
                })
            });
            assert_eq!(
                religion::city_pressure_q8(r, w.state(), relay, last),
                Some((faith, 512))
            );
            religion::settle_pressure(r, w, A);
            let s = w.state();
            assert_eq!(s.suzerain(C), Some(A));
            assert_eq!(s.diplomacy().get(A, C).envoys_sent, 4);
            assert!(s.quest(A, C).is_none());
            // Two to Jerusalem, then four to its neighbor. Jerusalem itself
            // propagates one more when its own turn in the traversal arrives.
            assert_eq!(
                s.cities().get(jerusalem).unwrap().pressure_q8(faith),
                50 * 256
            );
            assert_eq!(s.cities().get(last).unwrap().pressure_q8(faith), 5 * 256);
        },
    );
}

#[test]
fn follower_only_change_rechecks_six_cities_without_another_initiation() {
    let (r, i) = stock_rules();
    let (mut sim, (unit, faith, city)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let faith = register(w, A, home);
        for x in [5, 9, 13, 17] {
            let city = found(w, A, x);
            w.edit_city(city, |c| c.found_religion(faith));
        }
        let city = found(w, B, 21);
        w.edit_city(city, |c| c.population = 4);
        w.edit_city(city, |c| {
            c.add_religion_pressure(faith, 200);
            c.initiate_majority();
        });
        let unit = spawn(w, A, i.missionary, 20);
        w.edit_unit(unit, |u| u.religion = Some(faith));
        (unit, faith, city)
    });
    let boosted = |s: &GameState| {
        s.players()
            .get(A)
            .unwrap()
            .civic_boosts
            .contains(r.boosts.as_ref().unwrap().conversion.index())
    };
    assert!(!boosted(sim.state()));
    let before = sim.state().cities().get(city).unwrap();
    assert_eq!(before.majority_religion(), Some(faith));
    assert_eq!(before.followers(faith), 2);
    issue(&mut sim, spread(unit));
    assert_eq!(sim.state().cities().get(city).unwrap().followers(faith), 3);
    assert!(boosted(sim.state()));
    assert_eq!(sim.state().victory().unwrap().kind, VictoryKind::Religion);
}

#[test]
fn outgoing_route_breaks_the_tie_at_founder_activation_and_returns_pressure_before_victory() {
    let (sim, _, ostia, china) = start();
    let (r, i) = stock_rules();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_met(A, B);
    let faith = register(&mut w, A, ostia);
    w.edit_city(china, |c| {
        c.food_stored = 1000;
        c.add_religion_pressure(faith, 245);
    });
    w.player_mut(A).unwrap().set_trade_capacity(1);
    let trader = spawn_at(&mut w, A, i.trader, PlotId::new(498));
    spawn_at(&mut w, A, i.scout, PlotId::new(495));
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    issue(
        &mut sim,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: china,
        }),
    );
    next(&mut sim, B);
    assert_eq!(
        sim.state().cities().get(china).unwrap().majority_religion(),
        None
    );
    let start = sim.state().cities().get(ostia).unwrap().pressure_q8(faith);
    let mut saved = reload(&sim);
    for sim in [&mut sim, &mut saved] {
        next(sim, A);
        let s = sim.state();
        let c = s.cities().get(china).unwrap();
        assert_eq!(c.pressure_q8(faith), 250 * 256);
        assert_eq!(c.followers(faith), 3);
        assert!(c.initiated(faith));
        // Chang'an is later in player order. It relays two from its
        // Holy Site plus one half from the incoming Roman route.
        assert_eq!(
            s.cities().get(ostia).unwrap().pressure_q8(faith),
            start + 640
        );
        let v = s.victory().unwrap();
        assert_eq!(
            (v.kind, v.winner, v.turn),
            (VictoryKind::Religion, A, s.turn())
        );
        assert_eq!(s.phase(), Phase::Finished);
    }
    assert_eq!(sim.state(), saved.state());
}

#[test]
fn captured_holy_city_reuses_a_slot_and_relays_the_winning_vote() {
    let (sim, (holy, relay, home, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 21);
        found(w, B, 16);
        let holy = found(w, A, 1);
        let faith = register(w, A, holy);
        w.transfer_city(holy, B);
        let relay = found(w, B, 11);
        w.transfer_city(holy, A);
        w.transfer_city(holy, B);
        w.edit_city(relay, |c| c.add_religion_pressure(faith, 46));
        (holy, relay, home, faith)
    });
    let mut s = reload(&sim).snapshot();
    let p = s.players().get(B).unwrap();
    assert_eq!(p.cities, [p.capital, relay, holy]);
    assert!(p.cities_in_slot_order().eq([p.capital, holy, relay]));
    assert!(s.pending_victory().is_none());
    assert!(s.players().get(B).unwrap().religion.is_none());
    assert_eq!(s.religions().get(faith).unwrap().holy_city, holy);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    religion::settle_passive_pressure(&mut w, B);
    assert_eq!(
        w.state().cities().get(relay).unwrap().pressure_q8(faith),
        46 * 256
    );
    religion::settle_passive_pressure(&mut w, A);
    let s = w.state();
    assert_eq!(s.cities().get(relay).unwrap().pressure_q8(faith), 50 * 256);
    assert_eq!(s.cities().get(home).unwrap().pressure_q8(faith), 256);
    let v = s.pending_victory().unwrap();
    assert_eq!((v.kind, v.winner), (VictoryKind::Religion, A));
}

#[test]
fn warrior_monks_bomb_belongs_to_the_founder_even_after_losing_the_local_vote() {
    let (r, i) = stock_rules();
    for builder in [A, B] {
        let (sim, (city, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
            let a = found(w, A, 3);
            let b = found(w, B, 7);
            let ours = register(w, A, a);
            let theirs = register(w, B, b);
            w.edit_religion(ours, |rel| rel.follower_belief = belief("warrior_monks"));
            let (city, victim, site, faith) = if builder == A {
                (a, b, 4, theirs)
            } else {
                (b, a, 6, ours)
            };
            w.edit_city(city, |c| c.found_religion(faith));
            w.claim_plot_for_city(victim, plot(5));
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: i.holy_site,
                    plot: plot(site),
                },
            );
            (city, faith)
        });
        let sim = reload(&sim);
        assert_eq!(
            sim.state().cities().get(city).unwrap().majority_religion(),
            Some(faith)
        );
        assert_eq!(sim.state().board().owner(plot(5)), Some(A));
    }
}

#[test]
fn combat_beliefs_check_the_attackers_own_tile_and_follow_reconversion() {
    let (r, i) = stock_rules();
    for (key, home, bonus) in [("defender_of_faith", true, 5), ("just_war", false, 10)] {
        let (sim, (unit, city, ours, theirs)) = scenario(&[PlayerKind::Major; 2], |w| {
            let a = found(w, A, 3);
            let b = found(w, B, 7);
            w.claim_plot_for_city(b, plot(5));
            let ours = register(w, A, a);
            let theirs = register(w, B, b);
            w.edit_religion(ours, |rel| rel.enhancer = Some(belief(key)));
            w.edit_city(b, |c| c.found_religion(ours));
            (
                spawn(w, A, i.warrior, if home { 4 } else { 5 }),
                if home { a } else { b },
                ours,
                theirs,
            )
        });
        let (from, to) = if home { (4, 5) } else { (5, 4) };
        let strength = |sim: &Simulator| {
            c6_sim::combat::evaluate_unit_strength(
                r,
                sim.state(),
                sim.runtime(),
                unit,
                true,
                AttackMode::Melee,
                None,
                plot(from),
                plot(to),
            )
        };
        let before = strength(&sim);
        let mut s = sim.snapshot();
        for (faith, expected) in [(theirs, before - bonus), (ours, before)] {
            s.world_mut(&mut DeltaLog::new())
                .edit_city(city, |c| c.found_religion(faith));
            let sim = Simulator::from_snapshot(s);
            assert_eq!(strength(&sim), expected, "{key}");
            s = sim.snapshot();
        }
    }
}
