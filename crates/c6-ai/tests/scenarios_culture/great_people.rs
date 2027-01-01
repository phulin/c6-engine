use super::*;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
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
use c6_sim::state::{ProductionItem, climate::MapSize};
use c6_sim::{CityOrder, ProgressionOrder};

fn choice(sim: &Simulator, id: PlayerId, class: G) -> Option<Choice> {
    c6_sim::progression::great_people::quote(sim.state(), id, class)
}

fn perform(sim: &mut Simulator, id: PlayerId, order: Order) {
    assert!(order.cost(sim.state(), id).is_ok());
    sim.execute(id, Command::GreatPerson(order)).unwrap();
}

fn restore(sim: &Simulator, id: PlayerId) -> Simulator {
    let mut state: GameState =
        serde_json::from_value(serde_json::to_value(sim.state()).unwrap()).unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(id);
    Simulator::from_snapshot(state)
}

fn claims(b_balance: i32) -> Simulator {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 15);
        w.add_city_building(city, BuildingKind::Amphitheater);
        for (actor, balance) in [(A, 5900), (B, b_balance)] {
            w.set_human_difficulty(actor, Some(Difficulty::Prince));
            w.set_gold(actor, 150000);
            w.change_person_points(actor, G::Writer, balance);
        }
        settle_great_people(w, A);
    })
    .0
}

#[test]
fn pool_draws_from_each_first_era_and_reserves_the_highest_balance() {
    let sim = claims(6000);
    assert_eq!(individuals().count(), 212);
    assert_eq!(
        individuals().filter(|(_, d)| d.class == G::Prophet).count(),
        16
    );
    assert!(!individuals().any(|(_, d)| d.key == "genghis_khan"));
    for (id, def) in individuals() {
        assert_eq!(id.definition(), Some(def));
        assert_eq!(individuals().filter(|(_, d)| d.key == def.key).count(), 1);
    }
    assert!(choice(&sim, A, G::Comandante).is_none());
    for class in G::TIMELINE {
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
    assert_eq!(sim.state().great_people().rejections, [(c.person, A)]);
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
    assert_eq!(
        sim.state().great_people().rejections,
        [(c.person, A), (c.person, B)]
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
fn active_computer_recruit_starts_without_moves() {
    let mut state = claims(0).snapshot();
    let mut runtime = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut runtime);
    w.set_human_difficulty(A, None);
    w.set_computer_difficulty(A, Some(Difficulty::Prince));
    let mut sim = Simulator::from_snapshot(state);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    perform(&mut sim, A, Recruit(writer));
    let id = sim.state().players().get(A).unwrap().units[0];
    assert!(sim.state().units().get(id).unwrap().movement.is_zero());
}

#[test]
fn recruited_individual_survives_restore_and_successor_advances_to_world_era() {
    let sim = claims(0);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_world_era(Era::Modern);
    let mut sim = Simulator::from_snapshot(state);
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
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.complete_wonder(c6_core::WonderKind::Oracle, city, plot(3));
        w.set_leader(A, Some(Leader::Pedro));
        w.set_faith(A, 33800);
        w.set_gold(A, 64999);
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
    let award = sim
        .state()
        .great_people()
        .recruitment_moments(A)
        .next()
        .unwrap();
    assert_eq!(award.person, c.person);
    assert_eq!(
        award.kind,
        c6_sim::state::great_people::RecruitmentKind::Faith
    );
    assert_eq!(award.era_score, 3);
    assert_eq!(sim.state().great_people().recruitment_moments(B).count(), 0);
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
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 16);
        w.add_city_building(city, BuildingKind::Amphitheater);
        w.set_leader(A, Some(Leader::Kupe));
        w.set_leader(B, Some(Leader::Mvemba));
        settle_great_people(w, A);
        assert_eq!(w.state().players().get(A).unwrap().faith, 0);
        let income = economy::treasury::income_with_production(w.state(), A, |_, _, _, _| {});
        assert_eq!(income.faith, 256);
        settle_great_people(w, A);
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
        w.set_climate_map_size(Some(MapSize::Duel));
        w.set_leader(B, Some(Leader::Saladin));
        w.set_gold(A, 110000);
    });
    let first = choice(&sim, A, G::Prophet).unwrap().person;
    perform(&mut sim, A, Patronize(first, Gold));
    assert!(choice(&sim, A, G::Prophet).is_none());
    for id in [A, B] {
        let p = sim.state().players().get(id).unwrap();
        assert_eq!(
            sim.state().units().get(p.units[0]).unwrap().kind,
            UnitKind::GreatProphet
        );
        assert!(sim.state().great_people().received(id, G::Prophet));
    }
    assert_eq!(sim.state().players().get(B).unwrap().ages.era_score, 1);
    assert_eq!(sim.state().great_people().past.len(), 2);
}
#[test]
fn project_claim_and_automatic_recruits_use_largest_matching_district_or_harbor() {
    let r = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let large = found(w, A, 10);
        found(w, B, 19);
        w.set_terrain(plot(1), Terrain::Coast, false);
        w.set_terrain(plot(11), Terrain::Coast, false);
        w.set_city_population(large, 4);
        for (city, kind, x) in [
            (home, DistrictKind::Campus, 3),
            (large, DistrictKind::Campus, 9),
            (large, DistrictKind::Harbor, 11),
        ] {
            economy::complete_item(
                w,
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
        economy::complete_item(w, home, ProductionItem::Project(k));
        w.set_gold(A, 110000);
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
    use c6_sim::state::congress::{Resolution, Target};
    let r = stock_rules();
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::TheaterSquare,
                plot: plot(3),
            },
        );
        w.set_leader(A, Some(Leader::Mvemba));
        w.add_congress_resolution(Resolution {
            target: Target::GreatPeople(G::Artist),
            support: false,
        });
        settle_great_people(w, A);
        let points = w.state().players().get(A).unwrap().gp_points;
        assert_eq!(
            [G::Writer, G::Artist, G::Musician].map(|g| points[g as usize]),
            [100, 0, 150]
        );
        let k = r
            .projects
            .iter()
            .find(|d| d.key == "theater_square_festival")
            .unwrap()
            .kind;
        economy::complete_item(w, city, ProductionItem::Project(k));
        let points = w.state().players().get(A).unwrap().gp_points;
        assert_eq!(
            [G::Writer, G::Artist, G::Musician].map(|g| points[g as usize]),
            [600, 0, 650]
        );
    });
    let accounts: Vec<_> =
        c6_sim::progression::great_people::point_accounts(sim.state(), A).collect();
    assert_eq!(accounts.len(), G::TIMELINE.len());
    for a in accounts {
        let expected = match a.class {
            G::Writer => (1536, 1536, 256),
            G::Musician => (1664, 1664, 384),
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
    let r = stock_rules();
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
            w.set_leader(A, leader);
            let majority = converted.then(|| {
                let religion = crate::religion(w, B, abroad);
                w.found_city_religion(city, religion);
                religion
            });
            economy::complete_item(
                w,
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
                assert_eq!(unit.kind, UnitKind::GreatProphet);
            } else {
                assert_eq!(unit.kind, UnitKind::Apostle);
                assert_eq!(unit.religion, majority);
            }
        });
    }
}

#[test]
fn unresolved_off_turn_claim_lapses_to_recruitment_at_the_next_round() {
    let mut sim = restore(&claims(0), B);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    let city = sim.state().players().get(B).unwrap().capital;
    for command in [
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: c6_core::TechKind::Mining,
        }),
        Command::Progression(ProgressionOrder::ChooseCivic {
            civic: c6_core::CivicKind::CodeOfLaws,
        }),
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item: ProductionItem::Unit(UnitKind::Warrior),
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
            .own_unit(unit)
            .and_then(|_| sim.state().great_people().individual(unit))
    };
    assert_eq!(identity(A), Some(writer));
    assert_eq!(identity(B), None);
}

#[test]
fn a_future_era_recruit_exhausts_the_class_and_the_snapshot_keeps_the_slot_empty() {
    let mut state = claims(0).snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_world_era(Era::Future);
    let mut sim = Simulator::from_snapshot(state);
    let writer = choice(&sim, A, G::Writer).unwrap().person;
    perform(&mut sim, A, Recruit(writer));
    let sim = restore(&sim, A);
    assert_eq!(choice(&sim, A, G::Writer), None);
    assert_eq!(sim.state().great_people().past.len(), 1);
    assert_eq!(sim.state().great_people().past[0].person, writer);
}
mod actions;
mod duel;
mod engineers;
mod mausoleum;
mod military;
mod placement_slots;
mod succession;
mod wonder_rewards;

#[test]
fn third_composition_waits_for_space_and_preserves_its_identity_after_reload() {
    use super::collections::{advance, create};
    use c6_sim::progression::works::{self, Order};
    use c6_sim::state::works::{Slot, Venue};

    let r = stock_rules();
    let broadway = r.wonders.iter().find(|w| w.key == "broadway").unwrap().kind;
    for name in ["dimitrie_cantemir", "scott_joplin"] {
        let (mut sim, city, creator) = actions::setup(name, None, |w, c| {
            w.complete_wonder(broadway, c, plot(3));
        });
        let turn = sim.state().turn();
        let person = sim.state().great_people().individual(creator).unwrap();
        let refresh = |w: &mut WorldMut<'_>| {
            w.set_unit_movement(creator, w.unit(creator).movement_start);
        };
        let check_works = |sim: &Simulator, count: usize| {
            assert_eq!(sim.state().units().get(creator).unwrap().charges, 0);
            assert_eq!(works::remaining_works(sim.state(), person).count(), count);
            assert!(
                PlayerView::from_simulator(sim, B)
                    .unwrap()
                    .own_unit(creator)
                    .is_none()
            );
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
        assert!(works::creation(sim.state(), A, creator).is_none());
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
            venue: Venue::Building(BuildingKind::Palace),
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
        let (y, t) = works::owner_output(sim.state(), c);
        assert_eq!((y.culture, t), (1200, 12));
    }
}

#[test]
fn discounted_scientist_refund_keeps_q8_precision_through_reload() {
    for balance in [4700, 4800] {
        let mut sim = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 15);
            w.add_city_building(city, BuildingKind::Library);
            for actor in [A, B] {
                w.set_human_difficulty(actor, Some(Difficulty::Prince));
            }
            w.set_leader(B, Some(Leader::Pedro));
            w.set_gold(B, 150000);
            w.change_person_points(A, G::Scientist, 5900);
            w.change_person_points(B, G::Scientist, balance);
            settle_great_people(w, A);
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
        let account = c6_sim::progression::great_people::point_accounts(sim.state(), B)
            .find(|a| a.class == G::Scientist)
            .unwrap();
        assert_eq!((account.total_q8, account.earned_q8), (2457, 0));
    }
}

#[test]
fn both_publication_commands_report_one_activation_before_creation() {
    let r = stock_rules();
    let broadway = r.wonders.iter().find(|w| w.key == "broadway").unwrap().kind;
    let (base, _, unit) = actions::setup("scott_joplin", None, |w, c| {
        w.complete_wonder(broadway, c, plot(3))
    });

    let slot = c6_sim::progression::works::creation(base.state(), A, unit)
        .unwrap()
        .slot;
    let mut sim = Simulator::from_snapshot(base.snapshot());
    let direct = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    let mut alias = Simulator::from_snapshot(base.snapshot());
    let selected = alias
        .execute(
            A,
            Command::GreatWork(c6_sim::progression::works::Order::Create {
                creator: unit,
                slot,
            }),
        )
        .unwrap();
    assert_eq!(direct, selected);

    assert_eq!(sim.state(), alias.state());
}

#[test]
fn scottish_scientist_bonus_survives_pillage_and_stacks_on_repair() {
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::RobertTheBruce));
        let city = found(w, A, 2);
        found(w, B, 16);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(3),
            },
        );
        w.set_city_luxury_amenities(city, 8);
        let district = w.state().board().district(plot(3)).unwrap();
        let points = |s: &c6_sim::state::GameState| {
            c6_sim::progression::great_people::point_accounts(s, A)
                .find(|a| a.class == G::Scientist)
                .unwrap()
                .recurring_q8
        };
        // The ordinary Campus point stops. The two Ecstatic points stay.
        assert_eq!(points(w.state()), 3 * 256);
        w.set_district_pillaged(district, true);
        assert_eq!(points(w.state()), 2 * 256);
        w.repair_district(district);
        assert_eq!(points(w.state()), 5 * 256);
    });
}
