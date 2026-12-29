use super::*;
use c6_rules::{
    Difficulty, Era, GreatPersonClass as G, Leader,
    great_people::{IndividualId, individuals},
};
use c6_sim::progression::great_people::{
    Choice,
    Currency::*,
    Order::{self, *},
    settle_great_people,
};
use c6_sim::{CityOrder, ProgressionOrder};
use c6_state::{ProductionItem, climate::MapSize};

fn choice(sim: &Simulator, id: PlayerId, class: G) -> Option<Choice> {
    PlayerView::from_simulator(sim, id)
        .unwrap()
        .great_people()
        .find(|o| o.person.definition().unwrap().class == class)
}

fn perform(sim: &mut Simulator, id: PlayerId, order: Order) {
    assert!(
        PlayerView::from_simulator(sim, id)
            .unwrap()
            .can_choose_great_person(order)
    );
    sim.execute(id, Command::GreatPerson(order)).unwrap();
}

fn restore(sim: &Simulator, id: PlayerId) -> Simulator {
    let mut state: GameState =
        serde_json::from_value(serde_json::to_value(sim.state()).unwrap()).unwrap();
    state.world_mut(&mut DeltaLog::new()).set_active_player(id);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn claims(b_balance: i32) -> Simulator {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 15);
        w.add_city_building(city, ids.amphitheater);
        for (actor, balance) in [(A, 5900), (B, b_balance)] {
            let mut p = w.player_mut(actor).unwrap();
            p.set_human_difficulty(Some(Difficulty::Prince));
            p.set_gold(150000);
            w.change_person_points(actor, G::Writer, balance);
        }
        settle_great_people(r, ids, w, A);
    })
    .0
}

#[test]
fn pool_draws_from_each_first_era_and_reserves_the_highest_balance() {
    let sim = claims(6000);
    assert_eq!(individuals().count(), 202);
    assert_eq!(
        individuals().filter(|(_, d)| d.class == G::Prophet).count(),
        16
    );
    assert!(!individuals().any(|(_, d)| d.key == "genghis_khan"));
    for (id, def) in individuals() {
        assert_eq!(id.definition(), Some(def));
        assert_eq!(individuals().filter(|(_, d)| d.key == def.key).count(), 1);
    }
    for class in G::ALL {
        let c = choice(&sim, A, class).unwrap();
        let expected = match class {
            G::Engineer => (Era::Medieval, 120),
            G::Artist => (Era::Renaissance, 240),
            G::Musician => (Era::Industrial, 420),
            _ => (Era::Classical, 60),
        };
        assert_eq!(
            (c.person.definition().unwrap().era, c.points_cost),
            expected
        );
    }
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    assert!(
        sim.obligations(A)
            .contains(&Obligation::ClaimGreatPerson(writer))
    );
    assert!(
        sim.validate(A, &Command::GreatPerson(Patronize(writer, Gold)))
            .is_err()
    );
    assert!(!choice(&sim, B, G::Writer).unwrap().can_recruit);
    assert_eq!(choice(&sim, B, G::Writer).unwrap().gold_cost, None);
    let higher = claims(6001);
    assert_eq!(
        higher
            .state()
            .great_people()
            .offer(G::Writer)
            .unwrap()
            .claimant,
        None
    );
    assert!(choice(&higher, B, G::Writer).unwrap().can_recruit);
}

#[test]
fn passing_reduces_global_price_and_reoffers_then_retires_when_everyone_passes() {
    let mut sim = claims(4800);
    let c = choice(&sim, A, G::Writer).unwrap();
    assert_eq!(c.pass_cost, Some(12));
    perform(&mut sim, A, Pass(c.person));
    let current = sim.state().great_people().offer(G::Writer).unwrap();
    assert!(current.passed.contains(A.index()));
    assert_eq!((current.cost, current.claimant), (48, Some(B)));
    assert_eq!(
        sim.state().players().get(A).unwrap().gp_points[G::Writer as usize],
        4800
    );
    assert!(
        sim.validate(A, &Command::GreatPerson(Recruit(c.person)))
            .is_err()
    );
    let mut sim = restore(&sim, B);
    assert_eq!(choice(&sim, B, G::Writer).unwrap().pass_cost, Some(9));
    perform(&mut sim, B, Pass(c.person));
    assert_eq!(
        sim.state().players().get(B).unwrap().gp_points[G::Writer as usize],
        3900
    );
    assert_eq!(sim.state().great_people().past[0].cost, 39);
    assert_eq!(sim.state().great_people().past[0].recipient, None);
    let next = choice(&sim, B, G::Writer).unwrap();
    assert_ne!(next.person, c.person);
    assert_eq!(next.points_cost, 60);
    assert!(
        sim.validate(B, &Command::GreatPerson(Patronize(c.person, Gold)))
            .is_err()
    );
}

#[test]
fn passes_are_per_player_and_an_unclaimed_offer_keeps_its_discount() {
    let mut sim = claims(4700);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    perform(&mut sim, A, Pass(writer));
    let a = choice(&sim, A, G::Writer).unwrap();
    assert_eq!(
        (a.gold_cost, a.faith_cost, a.can_recruit),
        (None, None, false)
    );
    let mut sim = restore(&sim, B);
    assert_eq!(choice(&sim, B, G::Writer).unwrap().gold_cost, Some(215));
    perform(&mut sim, B, Patronize(writer, Gold));
    assert_eq!(sim.state().great_people().past[0].cost, 48);
    let p = sim.state().players().get(B).unwrap();
    assert_eq!(
        (p.gold, p.ages.era_score, p.gp_points[G::Writer as usize]),
        (128500, 1, 0)
    );
    assert_eq!(
        sim.state().great_people().individual(p.units[0]),
        Some(writer)
    );
}
#[test]
fn recruited_individual_survives_restore_and_successor_advances_to_world_era() {
    let sim = claims(0);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .set_world_era(Era::Modern);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    perform(&mut sim, A, Recruit(writer));
    let sim = restore(&sim, A);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gp_points[G::Writer as usize], 0);
    let u = sim.state().units().get(p.units[0]).unwrap();
    assert!(!u.movement.is_zero());
    assert!(!u.has_moved && !u.acted_this_turn);
    assert_eq!(sim.state().great_people().individual(u.id), Some(writer));
    let next = choice(&sim, A, G::Writer).unwrap();
    assert_eq!(
        (next.person.definition().unwrap().era, next.points_cost),
        (Era::Modern, 660)
    );
    assert!(
        sim.validate(A, &Command::GreatPerson(Recruit(writer)))
            .is_err()
    );
}

#[test]
fn oracle_faith_discount_pedro_refund_and_patronage_fraction_are_independent() {
    let ids = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.complete_wonder(ids.oracle, city, plot(3));
        let mut p = w.player_mut(A).unwrap();
        p.set_leader(Some(Leader::Pedro));
        p.set_faith(33800);
        p.set_gold(64999);
        w.change_person_points(A, G::Scientist, 3099);
    });
    let c = choice(&sim, A, G::Scientist).unwrap();
    assert_eq!((c.gold_cost, c.faith_cost), (Some(650), Some(338)));
    let snap = sim.snapshot();
    for bad in [
        Recruit(c.person),
        Pass(c.person),
        Patronize(c.person, Gold),
        Recruit(IndividualId(u16::MAX)),
    ] {
        assert!(sim.execute(A, Command::GreatPerson(bad)).is_err());
        assert_eq!(sim.state(), &snap);
    }
    perform(&mut sim, A, Patronize(c.person, Faith));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let award = view.recruitment_moments().next().unwrap();
    assert_eq!(award.person, c.person);
    assert_eq!(award.kind, c6_state::great_people::RecruitmentKind::Faith);
    assert_eq!(award.era_score, 3);
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .recruitment_moments()
            .count(),
        0
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(
        (p.faith, p.gold, p.gp_points[G::Scientist as usize]),
        (0, 64999, 1299)
    );
    assert_eq!(p.ages.era_score, 3);
    assert_eq!(p.science_overflow, 0);
    let unit = sim.state().units().get(p.units[0]).unwrap();
    assert!(unit.movement.is_zero());
    assert!(unit.has_moved && unit.acted_this_turn);
    assert_eq!(unit.charges, c.person.definition().unwrap().action_charges);
}

#[test]
fn class_exclusions_turn_unused_per_turn_points_into_faith_and_admirals_need_water() {
    let (r, ids) = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 16);
        w.add_city_building(city, ids.amphitheater);
        w.player_mut(A).unwrap().set_leader(Some(Leader::Kupe));
        w.player_mut(B).unwrap().set_leader(Some(Leader::Mvemba));
        settle_great_people(r, ids, w, A);
        assert_eq!(w.state().players().get(A).unwrap().faith, 0);
        let income =
            economy::treasury::income_with_production(r, ids, w.state(), A, |_, _, _, _| {});
        assert_eq!(income.faith, 256);
        settle_great_people(r, ids, w, A);
    });
    assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
    assert_eq!(choice(&sim, A, G::Writer).unwrap().gold_cost, None);
    assert_eq!(choice(&sim, B, G::Prophet).unwrap().faith_cost, None);
    assert_eq!(choice(&sim, A, G::Admiral).unwrap().faith_cost, None);
    assert_eq!(choice(&sim, A, G::Artist).unwrap().gold_cost, Some(3800));
}

#[test]
fn prophets_respect_duel_cap_and_arabia_receives_the_last_one_free() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 16);
        w.edit_climate(|c| c.map_size = Some(MapSize::Duel));
        w.player_mut(B).unwrap().set_leader(Some(Leader::Saladin));
        w.player_mut(A).unwrap().set_gold(110000);
    });
    let first = choice(&sim, A, G::Prophet).unwrap().person;
    perform(&mut sim, A, Patronize(first, Gold));
    assert!(choice(&sim, A, G::Prophet).is_none());
    for id in [A, B] {
        let p = sim.state().players().get(id).unwrap();
        assert_eq!(
            sim.state().units().get(p.units[0]).unwrap().kind,
            sim.stock_ids().great_prophet
        );
        assert!(sim.state().great_people().received(id, G::Prophet));
    }
    assert_eq!(sim.state().players().get(B).unwrap().ages.era_score, 1);
    assert_eq!(sim.state().great_people().past.len(), 2);
}
#[test]
fn project_claim_and_automatic_recruits_use_largest_matching_district_or_harbor() {
    let (r, ids) = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let large = found(w, A, 10);
        found(w, B, 19);
        w.set_terrain(plot(1), Terrain::Coast, false);
        w.set_terrain(plot(11), Terrain::Coast, false);
        w.edit_city(large, |c| c.population = 4);
        for (city, kind, x) in [
            (home, ids.campus, 3),
            (large, ids.campus, 9),
            (large, ids.harbor, 11),
        ] {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        w.change_person_points(A, G::Scientist, 5000);
        let k = r
            .projects
            .iter()
            .find(|d| d.key == "campus_research_grants")
            .unwrap()
            .kind;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, home, ProductionItem::Project(k));
        w.player_mut(A).unwrap().set_gold(110000);
    });
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gp_points[G::Scientist as usize], 0);
    let scientist = sim.state().units().get(p.units[0]).unwrap();
    assert_eq!(scientist.plot, plot(10));
    let person = choice(&sim, A, G::Admiral).unwrap().person;
    perform(&mut sim, A, Patronize(person, Gold));
    let unit = sim.state().players().get(A).unwrap().units[1];
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(11));
}

#[test]
fn theater_earns_three_classes_and_congress_blocks_all_sources_including_projects() {
    use c6_state::congress::{Resolution, Target};
    let (r, ids) = stock_rules();
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            ProductionItem::District {
                kind: ids.theater_square,
                plot: plot(3),
            },
        );
        w.player_mut(A).unwrap().set_leader(Some(Leader::Mvemba));
        w.edit_congress(|c| {
            c.resolutions.push(Resolution {
                target: Target::GreatPeople(G::Artist),
                support: false,
            })
        });
        settle_great_people(r, ids, w, A);
        let points = w.state().players().get(A).unwrap().gp_points;
        assert_eq!(
            [G::Writer, G::Artist, G::Musician].map(|g| points[g as usize]),
            [150, 0, 150]
        );
        let k = r
            .projects
            .iter()
            .find(|d| d.key == "theater_square_festival")
            .unwrap()
            .kind;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::Project(k));
        let points = w.state().players().get(A).unwrap().gp_points;
        assert_eq!(
            [G::Writer, G::Artist, G::Musician].map(|g| points[g as usize]),
            [650, 0, 650]
        );
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let accounts: Vec<_> = view.great_person_points().collect();
    assert_eq!(accounts.len(), G::COUNT);
    for a in accounts {
        let expected = match a.class {
            G::Writer | G::Musician => (1664, 1664, 384),
            _ => (0, 0, 0),
        };
        assert_eq!(
            (a.total_q8, a.earned_q8, a.recurring_q8),
            expected,
            "{:?}",
            a.class
        );
    }
}

#[test]
fn stonehenge_uses_the_current_prophet_or_grants_an_apostle_to_excluded_players() {
    let (r, ids) = stock_rules();
    let stone = r
        .wonders
        .iter()
        .find(|d| d.key == "stonehenge")
        .unwrap()
        .kind;
    for (leader, converted) in [
        (None, false),
        (Some(Leader::Mvemba), true),
        (Some(Leader::Mvemba), false),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            let abroad = found(w, B, 17);
            w.player_mut(A).unwrap().set_leader(leader);
            let majority = converted.then(|| {
                let religion = crate::layers::religion(w, B, abroad);
                w.edit_city(city, |c| c.found_religion(religion));
                religion
            });
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::Wonder {
                    kind: stone,
                    plot: plot(3),
                },
            );
            let p = w.state().players().get(A).unwrap();
            assert_eq!(
                w.state().great_people().received(A, G::Prophet),
                leader.is_none()
            );
            if leader.is_some() && majority.is_none() {
                // A free Apostle still needs a religion to represent.
                assert!(p.units.is_empty());
                return;
            }
            assert_eq!(p.units.len(), 1);
            let unit = w.state().units().get(p.units[0]).unwrap();
            if leader.is_none() {
                assert_eq!(unit.kind, ids.great_prophet);
            } else {
                assert_eq!(unit.kind, ids.apostle);
                assert_eq!(unit.religion, majority);
            }
        });
    }
}

#[test]
fn unresolved_off_turn_claim_lapses_to_recruitment_at_the_next_round() {
    let mut sim = restore(&claims(0), B);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    let ids = sim.stock_ids();
    let city = sim.state().players().get(B).unwrap().capital;
    for command in [
        Command::Progression(ProgressionOrder::ChooseTech { tech: ids.mining }),
        Command::Progression(ProgressionOrder::ChooseCivic {
            civic: ids.c_code_of_laws,
        }),
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Unit(ids.warrior),
        }),
        Command::EndTurn,
    ] {
        sim.execute(B, command).unwrap();
    }
    assert_eq!(sim.state().active_player(), A);
    assert!(
        !sim.obligations(A)
            .contains(&Obligation::ClaimGreatPerson(writer))
    );
    let unit = sim.state().players().get(A).unwrap().units[0];
    let identity = |id| {
        PlayerView::from_simulator(&sim, id)
            .unwrap()
            .great_person_identity(unit)
    };
    assert_eq!(identity(A), Some(writer));
    assert_eq!(identity(B), None);
}

#[test]
fn a_future_era_recruit_exhausts_the_class_and_the_snapshot_keeps_the_slot_empty() {
    let mut state = claims(0).snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .set_world_era(Era::Future);
    let mut sim = Simulator::from_snapshot(state);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    perform(&mut sim, A, Recruit(writer));
    let sim = restore(&sim, A);
    assert_eq!(choice(&sim, A, G::Writer), None);
    assert_eq!(sim.state().great_people().past.len(), 1);
    assert_eq!(sim.state().great_people().past[0].person, writer);
}
#[path = "great_people/actions.rs"]
mod actions;
#[path = "great_people/duel.rs"]
mod duel;
#[path = "great_people/engineers.rs"]
mod engineers;
#[path = "great_people/mausoleum.rs"]
mod mausoleum;
#[path = "great_people/military.rs"]
mod military;
#[path = "great_people/placement_slots.rs"]
mod placement_slots;
#[path = "great_people/succession.rs"]
mod succession;
#[path = "great_people/wonder_rewards.rs"]
mod wonder_rewards;

#[test]
fn third_composition_waits_for_space_and_preserves_its_identity_after_reload() {
    use super::collections::{advance, create};
    use c6_sim::progression::works::{self, Order};
    use c6_state::works::{Slot, Venue};

    let (r, ids) = stock_rules();
    let broadway = r.wonders.iter().find(|w| w.key == "broadway").unwrap().kind;
    for name in ["dimitrie_cantemir", "scott_joplin"] {
        let (mut sim, city, creator) = actions::setup(name, None, |w, c| {
            w.complete_wonder(broadway, c, plot(3));
        });
        let turn = sim.state().turn();
        let person = sim.state().great_people().individual(creator).unwrap();
        let refresh = |w: &mut WorldMut<'_>| {
            w.edit_unit(creator, |u| u.movement = u.movement_start);
        };
        let check_works = |sim: &Simulator, count: usize| {
            assert_eq!(sim.state().units().get(creator).unwrap().charges, 0);
            let owner = PlayerView::from_simulator(sim, A).unwrap();
            let other = PlayerView::from_simulator(sim, B).unwrap();
            assert_eq!(owner.remaining_works(creator).count(), count);
            assert!(other.remaining_works(creator).next().is_none());
        };
        check_works(&sim, 3);
        let first = create(&mut sim, creator);
        assert_eq!(first.authorship.unwrap().id.ordinal, 0);
        sim = advance(&sim, turn + 1, refresh);
        check_works(&sim, 2);
        let second = create(&mut sim, creator);
        assert_eq!(second.authorship.unwrap().id.ordinal, 1);
        sim = advance(&sim, turn + 2, refresh);
        check_works(&sim, 1);
        assert!(works::creation(r, sim.state(), A, creator).is_none());
        assert!(
            sim.execute(
                A,
                Command::GreatWork(Order::Create {
                    creator,
                    slot: first.slot
                })
            )
            .is_err()
        );
        let to = Slot {
            city,
            venue: Venue::Building(ids.palace),
            index: 0,
        };
        sim.execute(
            A,
            Command::GreatWork(Order::Move {
                from: first.slot,
                to,
            }),
        )
        .unwrap();
        let last = create(&mut sim, creator);
        assert_eq!(last.slot, first.slot);
        assert_eq!(
            last.authorship.unwrap().id,
            c6_rules::works::WorkId { person, ordinal: 2 }
        );
        sim = advance(&sim, turn + 3, |_| {});
        assert!(sim.state().units().get(creator).is_none());
        assert_eq!(sim.state().great_people().created.len(), 3);
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.works.contains(&last));
        let (y, t) = works::owner_output(r, sim.state(), c);
        assert_eq!((y.culture, t), (1200, 12));
    }
}

#[test]
fn discounted_scientist_refund_keeps_q8_precision_through_reload() {
    let (r, ids) = stock_rules();
    for balance in [4700, 4800] {
        let mut sim = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 15);
            w.add_city_building(city, ids.library);
            for actor in [A, B] {
                w.player_mut(actor)
                    .unwrap()
                    .set_human_difficulty(Some(Difficulty::Prince));
            }
            let mut p = w.player_mut(B).unwrap();
            p.set_leader(Some(Leader::Pedro));
            p.set_gold(150000);
            w.change_person_points(A, G::Scientist, 5900);
            w.change_person_points(B, G::Scientist, balance);
            settle_great_people(r, ids, w, A);
        })
        .0;
        let scientist = choice(&sim, A, G::Scientist).unwrap().person;
        perform(&mut sim, A, Pass(scientist));
        let mut sim = restore(&sim, B);
        perform(
            &mut sim,
            B,
            if balance == 4800 {
                Recruit(scientist)
            } else {
                Patronize(scientist, Gold)
            },
        );
        let sim = restore(&sim, B);
        let earned = sim.state().great_people().past[0];
        assert_eq!((earned.person, earned.cost), (scientist, 48));
        let p = sim.state().players().get(B).unwrap();
        let k = G::Scientist as usize;
        // floor(48 * 20% * 256) = 2457, just below 9.60.
        assert_eq!((p.gp_points[k], p.gp_fractions.balance[k]), (959, 49));
        let account = PlayerView::from_simulator(&sim, B)
            .unwrap()
            .great_person_points()
            .find(|a| a.class == G::Scientist)
            .unwrap();
        assert_eq!((account.total_q8, account.earned_q8), (2457, 0));
    }
}

#[test]
fn both_publication_commands_report_one_activation_before_creation() {
    let (r, _) = stock_rules();
    let broadway = r.wonders.iter().find(|w| w.key == "broadway").unwrap().kind;
    let (base, _, unit) = actions::setup("scott_joplin", None, |w, c| {
        w.complete_wonder(broadway, c, plot(3))
    });
    let person = base.state().great_people().individual(unit).unwrap();
    let slot = c6_sim::progression::works::creation(r, base.state(), A, unit)
        .unwrap()
        .slot;
    let mut sim = Simulator::from_snapshot(base.snapshot()).with_runtime_verification(true);
    let direct = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    let mut alias = Simulator::from_snapshot(base.snapshot()).with_runtime_verification(true);
    let selected = alias
        .execute(
            A,
            Command::GreatWork(c6_sim::progression::works::Order::Create {
                creator: unit,
                slot,
            }),
        )
        .unwrap();
    assert_eq!(direct.events, selected.events);
    assert_eq!(
        direct.events.first(),
        Some(&GameEvent::GreatPersonActivated {
            unit,
            class: G::Musician,
            person
        })
    );
    assert_eq!(
        direct
            .events
            .iter()
            .filter(|e| matches!(e, GameEvent::GreatPersonActivated { .. }))
            .count(),
        1
    );
    assert_eq!(sim.state(), alias.state());
}
