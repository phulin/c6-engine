use super::{pacts::reload, *};
use c6_core::{CivicKind, ResourceKind, UnitKind};
use c6_rules::{
    Alliance, Era,
    GameSpeed::{self, *},
    GreatPersonClass, Leader,
};
use c6_sim::state::{
    PlayerKind::*,
    congress::{Issue, Resolution, Target, Vote},
    diplomacy::{Deal, DiplomaticMission::*, Payment, Terms, WarCause},
};
use c6_sim::{
    DiplomacyOrder as Action,
    diplomacy::{congress, deals},
};

fn view(sim: &Simulator, who: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, who).unwrap()
}
fn partners(w: &mut WorldMut<'_>) {
    found(w, A, 2);
    found(w, B, 12);
    w.set_met(A, B);
    w.edit_player(A, |player| player.set_gold(100000));
}
#[test]
fn mixed_terms_keep_gold_and_luxury_deadlines_separate_from_access() {
    for (speed, end) in [
        (Online, 21),
        (Quick, 26),
        (Standard, 31),
        (Epic, 41),
        (Marathon, 61),
    ] {
        let (mut sim, ()) = scenario_at_speed(&[Major; 2], speed, |w| {
            partners(w);
            w.edit_player_facts(A, |p| {
                p.civics.insert(CivicKind::EarlyEmpire.index());
            });
            w.edit_player(A, |p| {
                p.free_luxuries.push((ResourceKind::Jeans, 1));
            });
        });
        let terms = Terms {
            give: Payment {
                resources: vec![(ResourceKind::Jeans, 1)],
                open_borders: true,
                gold_per_turn: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        sim.execute(A, Command::Deal(deals::Order::Offer { to: B, terms }))
            .unwrap();
        let mut sim = reload(&sim, B, 1);
        sim.execute(B, Command::Deal(deals::Order::Accept { from: A }))
            .unwrap();
        assert_eq!(
            sim.state()
                .diplomacy()
                .deals()
                .iter()
                .filter(|d| d.partner(A).is_some()
                    && !(d.active && sim.state().is_at_war(d.from, d.to)))
                .count(),
            if speed == Standard { 1 } else { 2 }
        );
        let mut s: GameState =
            bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
        let mut context = c6_sim::SimRuntime::setup();
        for t in 2..=end.max(31) {
            let mut w = s.world_mut(&mut context);
            w.set_turn(t);
            deals::settle(&mut w);
            assert_eq!(s.diplomacy().has_open_borders(A, B), t < end);
            let supply = economy::luxuries::supply(
                stock_rules(),
                &s,
                s.players().get(B).unwrap(),
                ResourceKind::Jeans,
            )
            .unwrap();
            assert_eq!(supply.imported, i32::from(t < 31));
            assert_eq!(
                s.diplomacy()
                    .deals()
                    .iter()
                    .any(|d| d.terms.give.gold_per_turn > 0),
                t < 31
            );
            assert_eq!(s.players().get(B).unwrap().gold, 0);
        }
        assert!(s.diplomacy().deals().is_empty());
    }
}

#[test]
fn denounce_wait_minimum_war_and_truce_use_distinct_half_scaling_rows() {
    for (speed, notice, minimum) in [
        (Online, 5, 8),
        (Quick, 5, 9),
        (Epic, 10, 15),
        (Marathon, 15, 25),
    ] {
        let (mut sim, ()) = scenario_at_speed(&[Major; 2], speed, partners);
        sim.execute(A, Command::Diplomacy(Action::Denounce { target: B }))
            .unwrap();
        let formal = Command::Diplomacy(Action::DeclareWarWithCause {
            target: B,
            cause: WarCause::Formal,
        });
        assert!(reload(&sim, A, notice).validate(A, &formal).is_err());
        sim = reload(&sim, A, notice + 1);
        sim.execute(A, formal).unwrap();
        let peace = Command::Diplomacy(Action::MakePeace { target: B });
        let end = notice + 1 + minimum;
        assert!(reload(&sim, A, end - 1).validate(A, &peace).is_err());
        sim = reload(&sim, A, end);
        sim.execute(A, peace).unwrap();
        super::pacts::accept_peace(&mut sim, A, B);
        assert_eq!(
            view(&sim, A).relation(B).unwrap().peace_until,
            end + minimum
        );
        assert!(!view(&reload(&sim, A, end + minimum - 1), A).can_declare_war(B));
        assert!(view(&reload(&sim, A, end + minimum), A).can_declare_war(B));
    }
}

#[test]
fn mission_price_rounds_after_scaling_and_only_transfers_on_consent() {
    for (speed, delegation, embassy) in [
        (Online, 1000, 2500),
        (Quick, 1500, 3000),
        (Epic, 3500, 7500),
        (Marathon, 7500, 15000),
    ] {
        for (mission, price) in [(Delegation, delegation), (Embassy, embassy)] {
            let (mut sim, ()) = scenario_at_speed(&[Major; 2], speed, |w| {
                partners(w);
                if mission == Embassy {
                    w.edit_player_facts(A, |facts| {
                        facts.civics.insert(CivicKind::DiplomaticService.index())
                    });
                }
            });
            assert_eq!(
                c6_sim::diplomacy::missions::available(sim.state(), A, B),
                Some(mission)
            );
            sim.execute(
                A,
                Command::Diplomacy(Action::OfferMission { target: B, mission }),
            )
            .unwrap();
            assert_eq!(view(&sim, A).player().gold, 100000);
            sim = reload(&sim, B, 1);
            sim.execute(
                B,
                Command::Diplomacy(Action::AnswerMission {
                    sender: A,
                    accept: true,
                }),
            )
            .unwrap();
            assert_eq!(view(&sim, A).player().gold, 100000 - price);
            assert_eq!(view(&sim, B).player().gold, price);
        }
    }
}
#[test]
fn military_alliance_threshold_is_scaled_in_raw_quarters_before_sight_changes() {
    for (speed, level2, level3) in [
        (Online, 160, 480),
        (Quick, 214, 643),
        (Epic, 480, 1440),
        (Marathon, 960, 2880),
    ] {
        let (mut sim, ()) = scenario_at_speed(&[Major, Major, Major], speed, |w| {
            partners(w);
            spawn(w, C, UnitKind::Settler, 20);
            w.add_deal(Deal {
                from: A,
                to: B,
                terms: Terms {
                    alliance: Some(Alliance::Military),
                    ..Default::default()
                },
                active: true,
                expires: 50,
            });
            w.set_alliance_points(A, B, level2 - 4);
            w.set_active_player(C);
        });
        assert!(!view(&sim, A).is_visible(plot(12)));
        sim.execute(C, Command::EndTurn).unwrap();
        assert!(view(&sim, A).is_visible(plot(12)));
        assert_eq!(sim.state().ally_at_level(A, Alliance::Military, 2), Some(B));
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        for (points, level) in [(level3 - 1, 2), (level3, 3)] {
            state
                .world_mut(&mut context)
                .set_alliance_points(A, B, points);
            assert_eq!(state.diplomacy().get(A, B).alliance_level(speed), level);
        }
    }
}

#[test]
fn levy_and_government_threshold_scale_while_war_weariness_decays_by_fifty() {
    let rules = stock_rules();
    for (speed, duration) in [(Online, 15), (Quick, 20), (Epic, 45), (Marathon, 90)] {
        let (mut sim, ()) = scenario_at_speed(&[Major, Major, CityState, Major], speed, |w| {
            partners(w);
            found(w, C, 19);
            w.set_met(A, C);
            w.add_envoys(A, C, 3);
            spawn(w, C, UnitKind::Warrior, 18);
            let d = PlayerId::new(3);
            spawn(w, d, UnitKind::Settler, 22);
            w.set_war(A, B, true);
            w.change_weariness(A, B, 450);
            let gov = rules.government(c6_core::GovernmentKind::Chiefdom);
            w.edit_player(A, |player| {
                player.influence_points = (speed.adjust(i32::from(gov.influence_threshold))
                    - i32::from(gov.influence))
                    * 100
            });
        });
        sim.execute(A, Command::Diplomacy(Action::Levy { city_state: C }))
            .unwrap();
        let levy = &sim.state().diplomacy().levies()[0];
        // C ticks later this same round, so the first round counts.
        assert_eq!(levy.expires, duration);
        let old = view(&sim, A).player().envoys_available;
        let d = PlayerId::new(3);
        sim = reload(&sim, d, 1);
        sim.execute(d, Command::EndTurn).unwrap();
        let p = view(&sim, A).player();
        assert_eq!(p.influence_points, 0);
        assert_eq!(p.envoys_available, old + 1);
        assert_eq!(view(&sim, A).relation(B).unwrap().weariness, 400);
    }
}

#[test]
fn spies_scale_travel_and_establishment_separately_from_missions_and_sources() {
    use crate::espionage::{advance, operate, training_at_speed};
    use c6_sim::espionage::Order;
    use c6_sim::state::espionage::Mission;
    let completion = |sim: &Simulator| {
        view(sim, A).player().espionage.spies[0]
            .unwrap()
            .station
            .unwrap()
            .assignment
            .unwrap()
            .completes
    };
    for (speed, arrival, mission, sources) in [
        (Online, 4, 4, 12),
        (Quick, 5, 5, 16),
        (Epic, 11, 12, 36),
        (Marathon, 22, 24, 72),
    ] {
        let (mut sim, city) = training_at_speed(speed);
        sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
            .unwrap();
        assert_eq!(completion(&sim), arrival);
        let mut sim = advance(sim.snapshot(), arrival);
        sim.execute(A, operate(Mission::GainSources)).unwrap();
        assert_eq!(completion(&sim), arrival + mission);
        let sim = advance(sim.snapshot(), arrival + mission);
        assert_eq!(
            view(&sim, A).player().espionage.sources_until(B, city),
            arrival + mission + sources
        );
        let (mut home, _) = training_at_speed(speed);
        let city = view(&home, A).player().capital;
        home.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
            .unwrap();
        let mut home = advance(home.snapshot(), completion(&home));
        home.execute(A, operate(Mission::Counterspy)).unwrap();
        assert_eq!(
            completion(&home),
            home.state().turn() + speed.adjust(16) as u32
        );
    }
}
#[test]
fn regular_agenda_and_competition_vote_use_distinct_speed_tables() {
    use c6_rules::CompetitionKind::WorldsFair;
    use c6_sim::state::congress::{Competition, Entrant, Stage};
    for (speed, period, base) in [
        (Online, 20, 2),
        (Quick, 25, 3),
        (Epic, 40, 7),
        (Marathon, 60, 15),
    ] {
        let (sim, ()) = scenario_at_speed(&[Major; 2], speed, |w| {
            partners(w);
            w.set_world_era(Era::Medieval);
            w.set_turn(period - 1);
            congress::advance(w);
            assert!(w.state().congress().agenda.is_empty());
            w.set_turn(period);
            congress::advance(w);
        });
        assert_eq!(sim.state().congress().next_session, period * 2);
        assert!(!sim.state().congress().agenda.is_empty());
        let (mut sim, ()) = scenario_at_speed(&[Major; 2], speed, |w| {
            partners(w);
            w.set_world_era(Era::Modern);
            w.set_turn(period);
            for p in [A, B] {
                w.edit_player(p, |player| player.diplomatic_favor = 100);
            }
            {
                w.edit_congress(|c| {
                    c.agenda.push(Issue::Competition(WorldsFair));
                    c.competitions.push(Competition {
                        kind: WorldsFair,
                        stage: Stage::Proposed,
                        start: period,
                        end: 0,
                        entrants: [A, B]
                            .into_iter()
                            .map(|player| Entrant { player, score: 0 })
                            .collect(),
                    });
                });
            };
        });
        let ballot = |support, votes| {
            Command::Vote(Vote {
                choice: Resolution {
                    target: Target::Competition(WorldsFair),
                    support,
                },
                votes,
            })
        };
        sim.execute(A, ballot(true, 3)).unwrap();
        assert_eq!(view(&sim, A).player().diplomatic_favor, 100 - 6 * base);
        sim = reload(&sim, B, period);
        sim.execute(B, ballot(false, 2)).unwrap();
        assert_eq!(view(&sim, B).player().diplomatic_favor, 100);
        let event = sim.state().congress().competition(WorldsFair).unwrap();
        assert_eq!((event.stage, event.end), (Stage::Approved, 2 * period));
    }
}

#[test]
fn swedish_favor_on_great_person_creation_scales_once() {
    use c6_sim::progression::great_people::{Order, settle_great_people};
    for speed in GameSpeed::ALL {
        let (mut sim, ()) = scenario_at_speed(&[Major; 2], speed, |w| {
            partners(w);
            let city = w.state().players().get(A).unwrap().capital;
            w.add_city_building(city, c6_core::BuildingKind::Amphitheater);
            w.edit_player(A, |p| {
                p.set_human_difficulty(Some(c6_rules::Difficulty::Prince));
            });
            w.edit_player_facts(A, |p| {
                p.leader = Some(Leader::Kristina);
            });
            w.change_person_points(A, GreatPersonClass::Writer, 30000);
            settle_great_people(w, A);
        });
        let before = view(&sim, A).player().diplomatic_favor;
        let writer = c6_sim::progression::great_people::quote(
            sim.rules(),
            sim.state(),
            A,
            GreatPersonClass::Writer,
        )
        .unwrap()
        .person;
        sim.execute(A, Command::GreatPerson(Order::Recruit(writer)))
            .unwrap();
        assert_eq!(
            view(&sim, A).player().diplomatic_favor - before,
            speed.adjust(50)
        );
    }
}
