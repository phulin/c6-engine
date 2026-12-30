use super::*;
use c6_core::{BuildingKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Channel, DistrictRole, Feature, WorkKind};
use c6_sim::{CityOrder, ProgressionOrder, UnitOrder};
use c6_sim::{
    modifiers,
    progression::{great_people, works},
};

pub(super) fn setup(
    name: &str,
    role: Option<DistrictRole>,
    extra: impl FnOnce(&mut WorldMut<'_>, CityId),
) -> (Simulator, CityId, UnitId) {
    let r = stock_rules();
    let (person, def) = individuals().find(|(_, i)| i.key == name).unwrap();
    let class = def.class;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 15);
        if let Some(role) = role.filter(|&role| role != DistrictRole::Center) {
            let kind = r
                .districts
                .iter()
                .find(|d| d.role == role && d.replaces.is_none())
                .unwrap()
                .kind;
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(3),
                },
            );
        }
        great_people::initialize(w);
        w.great_people_mut().current[class as usize]
            .as_mut()
            .unwrap()
            .person = person;
        let cost = w.state().great_people().offer(class).unwrap().cost;
        w.change_person_points(A, class, cost * 100);
        extra(w, city);
        city
    });
    perform(&mut sim, A, Recruit(person));
    let mut state = sim.snapshot();
    let unit = *state.players().get(A).unwrap().units.last().unwrap();
    assert_eq!(state.great_people().individual(unit), Some(person));
    state.world_mut(&mut c6_sim::SimRuntime::setup()).move_unit(
        unit,
        if role == Some(DistrictRole::Center) {
            plot(2)
        } else {
            plot(3)
        },
    );
    let sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    (sim, city, unit)
}

pub(super) fn activate(sim: &mut Simulator, unit: UnitId) {
    assert!(
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .can_activate_great_person(unit)
    );
    assert!(
        !PlayerView::from_simulator(sim, B)
            .unwrap()
            .can_activate_great_person(unit)
    );
    sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    assert!(sim.state().units().get(unit).is_none());
    assert!(
        sim.validate(A, &Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .is_err()
    );
}

#[test]
fn boosts_use_the_individuals_era_range_and_specific_tech() {
    let r = stock_rules();
    use Era::*;
    for (key, lo, hi, n, specific) in [
        ("aryabhata", Classical, Medieval, 3, None),
        ("euclid", Medieval, Medieval, 1, Some(TechKind::Mathematics)),
        ("omar_khayyam", Medieval, Renaissance, 2, None),
        ("emilie_du_chatelet", Renaissance, Industrial, 3, None),
        ("james_young", Industrial, Modern, 2, None),
        (
            "dmitri_mendeleev",
            Industrial,
            Industrial,
            1,
            Some(TechKind::Chemistry),
        ),
        ("alan_turing", Modern, Modern, 1, Some(TechKind::Computers)),
        ("albert_einstein", Modern, Atomic, 1, None),
        ("alfred_nobel", Modern, Atomic, 1, None),
        ("erwin_schrodinger", Atomic, Information, 3, None),
        (
            "abdus_salam",
            Information,
            Information,
            r.techs
                .iter()
                .filter(|t| t.has_boost && t.era == Information)
                .count(),
            None,
        ),
    ] {
        let (mut sim, _, unit) = setup(key, Some(DistrictRole::Campus), |w, _| {
            w.set_resource(plot(1), ResourceKind::Oil)
        });
        let prior = sim.state().players().get(A).unwrap().tech_boosts;
        let education = r.techs.iter().find(|t| t.key == "education").unwrap();
        assert!(prior.contains(education.kind.index()));
        let mut resumed = restore(&sim, A);
        activate(&mut sim, unit);
        activate(&mut resumed, unit);
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(
            p.tech_boosts,
            resumed.state().players().get(A).unwrap().tech_boosts
        );
        assert_eq!(
            r.techs
                .iter()
                .filter(|t| !prior.contains(t.kind.index())
                    && p.tech_boosts.contains(t.kind.index())
                    && (lo..=hi).contains(&t.era))
                .count(),
            n,
            "{key}"
        );
        if let Some(k) = specific {
            assert!(p.tech_boosts.contains(k.index()));
        }
        if key == "omar_khayyam" {
            assert_eq!(
                r.civics
                    .iter()
                    .filter(
                        |t| p.civic_boosts.contains(t.kind.index()) && (lo..=hi).contains(&t.era)
                    )
                    .count(),
                1
            );
        }
        if key == "james_young" {
            assert!(p.sees_resource(r.resource(ResourceKind::Oil)));
            assert!(!p.has_tech(r.resource(ResourceKind::Oil).reveal_tech.unwrap()));
            assert_eq!(
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .remembered_plot(plot(1))
                    .unwrap()
                    .resource,
                ResourceKind::Oil
            );
        }
        if key == "alfred_nobel" {
            let writer = choice(&sim, A, G::Writer).unwrap();
            assert!(writer.can_recruit);
            perform(&mut sim, A, Recruit(writer.person));
            assert_eq!(
                sim.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .person_points(G::Writer),
                10000
            );
        }
    }
}

#[test]
fn campus_building_grants_and_flat_yields_survive_restore() {
    let r = stock_rules();
    for (name, k, bonus) in [
        ("hypatia", BuildingKind::Library, 100),
        ("isaac_newton", BuildingKind::University, 200),
        ("albert_einstein", BuildingKind::ResearchLab, 400),
    ] {
        let (mut sim, city, u) = setup(name, Some(DistrictRole::Campus), |w, c| {
            if k == BuildingKind::ResearchLab {
                w.add_city_building(c, k);
            }
        });
        let before = economy::city_yields(r, sim.state(), city).science;
        activate(&mut sim, u);
        let sim = restore(&sim, A);
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.has_building(k));
        let added = if k == BuildingKind::ResearchLab {
            0
        } else {
            assert!(c.has_building(BuildingKind::Library));
            r.building(BuildingKind::Library).yields.science
                + if k == BuildingKind::University {
                    r.building(k).yields.science
                } else {
                    0
                }
        };
        assert_eq!(
            economy::city_yields(r, sim.state(), city).science - before,
            added + bonus,
            "{name}"
        );
    }
}

#[test]
fn requirements_reject_non_district_wrong_district_pillaged_stacked_and_exhausted() {
    let (sim, _, unit) = setup("hypatia", Some(DistrictRole::Campus), |_, _| {});
    for case in 0..6 {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let district = w.state().board().district(plot(3)).unwrap();
        match case {
            0 => w.move_unit(unit, plot(4)),
            1 => w.edit_district(district, |d| d.kind = c6_core::DistrictKind::HolySite),
            2 => w.edit_district(district, |d| d.pillaged = true),
            3 => {
                spawn(&mut w, A, w_kind(), 3);
            }
            4 => w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO),
            _ => w.edit_unit(unit, |u| u.charges = 0),
        }
        let mut sim = Simulator::from_snapshot(state);
        assert!(
            !PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_activate_great_person(unit),
            "{case}"
        );
        assert!(
            sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
                .is_err()
        );
        assert!(sim.state().units().get(unit).is_some());
    }
    fn w_kind() -> UnitKind {
        stock_rules().great_people_units[G::Scientist as usize].unwrap()
    }
}

#[test]
fn field_science_counts_each_tile_including_the_unit_plot() {
    for (name, expected) in [
        ("galileo_galilei", 50000),
        ("charles_darwin", 100000),
        ("janaki_ammal", 80000),
    ] {
        let (mut sim, _, unit) = setup(name, None, |w, _| {
            if name == "galileo_galilei" {
                for x in [4, 5] {
                    w.set_terrain(plot(x), Terrain::Mountain, false);
                }
                w.set_terrain(
                    PlotId::new(plot(3).index() as u32 + 24),
                    Terrain::Mountain,
                    false,
                );
            } else {
                for x in [3, 4] {
                    if name == "charles_darwin" {
                        // Dover is a passable pair, so Darwin can stand on it.
                        let dover = stock_rules()
                            .natural_wonders
                            .iter()
                            .position(|w| w.site.shape == c6_rules::natural::Footprint::Dover)
                            .unwrap();
                        w.set_natural_wonder(
                            plot(x),
                            c6_core::NaturalWonderKind::new(dover as u16),
                        );
                    } else {
                        w.set_feature(plot(x), Feature::Rainforest);
                    }
                }
            }
        });
        activate(&mut sim, unit);
        assert_eq!(
            sim.state().players().get(A).unwrap().science_overflow,
            expected,
            "{name}"
        );
    }
}

#[test]
fn hildegard_copies_only_the_chosen_holy_site_and_grants_faith() {
    let r = stock_rules();
    let (mut sim, city, unit) = setup(
        "hildegard_of_bingen",
        Some(DistrictRole::HolySite),
        |w, _| w.set_terrain(plot(4), Terrain::Mountain, false),
    );
    let before = economy::city_yields(r, sim.state(), city);
    let faith = sim.state().players().get(A).unwrap().faith;
    activate(&mut sim, unit);
    assert_eq!(sim.state().players().get(A).unwrap().faith, faith + 10000);
    assert_eq!(
        economy::city_yields(r, sim.state(), city).science - before.science,
        100
    );
}

#[test]
fn leakey_requires_local_artifacts_then_boosts_tourism() {
    use c6_sim::state::works::{Slot, Work};
    let r = stock_rules();
    let (sim, _, unit) = setup("mary_leakey", Some(DistrictRole::TheaterSquare), |_, _| {});
    assert!(
        sim.validate(A, &Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .is_err()
    );
    let (mut sim, city, unit) = setup(
        "mary_leakey",
        Some(DistrictRole::TheaterSquare),
        |w, city| {
            let building = r.archaeology.unwrap().museum;
            w.add_city_building(city, building);
            w.edit_city(city, |c| {
                for index in 0..2 {
                    c.works.push(Work {
                        relic: None,
                        authorship: None,
                        artifact: Some(c6_sim::state::archaeology::Artifact {
                            kind: index,
                            origin: A,
                            turn: 0,
                            site: c6_sim::state::archaeology::Record {
                                source: c6_sim::state::archaeology::Source::Battle,
                                plot: plot(10 + u32::from(index)),
                                actor: A,
                                opponent: None,
                                era: c6_rules::Era::Ancient,
                            },
                        }),
                        kind: WorkKind::Artifact,
                        creator: UnitId::NONE,
                        slot: Slot {
                            city,
                            venue: c6_sim::state::works::Venue::Building(building),
                            index,
                        },
                        movable_on: 0,
                    });
                }
            });
        },
    );
    let tourism = |s: &GameState| works::owner_output(r, s, s.cities().get(city).unwrap()).1;
    let before = tourism(sim.state());
    assert!(before > 0);
    activate(&mut sim, unit);
    assert_eq!(
        sim.state().players().get(A).unwrap().science_overflow,
        70000
    );
    assert_eq!(tourism(sim.state()), before * 4);
}

#[test]
fn sagan_requires_current_space_project_and_kwolek_installs_city_modifier() {
    let r = stock_rules();
    let (sim, city, unit) = setup("carl_sagan", Some(DistrictRole::Spaceport), |w, _| {
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Rocketry.index());
    });
    assert!(
        sim.validate(A, &Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .is_err()
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_city(city, |c| {
            c.queue = vec![c6_sim::state::ProductionOrder {
                item: ProductionItem::Project(c6_core::ProjectKind::EarthSatellite),
                progress: 0,
                fraction: 0,
                cost: 90000,
            }]
        });
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    activate(&mut sim, unit);
    assert_eq!(sim.state().players().get(A).unwrap().space.space_stage, 1);
    assert_eq!(
        sim.state().cities().get(city).unwrap().production_overflow,
        0
    );
    let (mut sim, city, unit) = setup("stephanie_kwolek", Some(DistrictRole::Spaceport), |_, _| {});
    activate(&mut sim, unit);
    assert_eq!(
        modifiers::sum_i32(
            r,
            sim.state(),
            c6_rules::TargetKind::City,
            Channel::SpaceProductionPercent,
            &modifiers::EvalContext::for_city(A, city)
        ),
        100
    );
}

#[test]
fn abu_switches_from_nearby_healing_to_permanent_land_healing() {
    for retire in [false, true] {
        let (mut sim, city, unit) = setup("abu_al_qasim_al_zahrawi", None, |w, _| {
            for x in [2, 6] {
                let warrior = spawn(w, A, UnitKind::Warrior, x);
                w.edit_unit(warrior, |u| u.hp = 20);
            }
        });
        if retire {
            activate(&mut sim, unit);
        }
        for command in [
            Command::Progression(ProgressionOrder::ChooseTech {
                tech: TechKind::Mining,
            }),
            Command::Progression(ProgressionOrder::ChooseCivic {
                civic: c6_core::CivicKind::CodeOfLaws,
            }),
            Command::City(CityOrder::SetProduction {
                city,
                item: ProductionItem::Unit(UnitKind::Warrior),
            }),
            Command::EndTurn,
        ] {
            sim.execute(A, command).unwrap();
        }
        crate::finish_recovery_round(&mut sim);
        let hp = |x| {
            sim.state()
                .units()
                .iter()
                .find(|(_, u)| u.plot == plot(x))
                .unwrap()
                .1
                .hp
        };
        assert_eq!((hp(2), hp(6)), if retire { (45, 35) } else { (60, 30) });
    }
}

#[test]
fn newton_grants_and_improves_the_owners_unique_university() {
    let r = stock_rules();
    let madrasa = r
        .buildings
        .iter()
        .find(|b| b.replaces == Some(BuildingKind::University))
        .unwrap();
    let (mut sim, city, u) = setup("isaac_newton", Some(DistrictRole::Campus), |w, _| {
        w.player_mut(A)
            .unwrap()
            .unique_buildings
            .insert(madrasa.kind.index());
    });
    let before = economy::city_yields(r, sim.state(), city).science;
    activate(&mut sim, u);
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.has_building(madrasa.kind) && !c.has_building(BuildingKind::University));
    assert_eq!(
        economy::city_yields(r, sim.state(), city).science - before,
        r.building(BuildingKind::Library).yields.science + madrasa.yields.science + 200
    );
}

fn hub(name: &str) -> (Simulator, CityId, UnitId) {
    setup(name, Some(DistrictRole::CommercialHub), |_, _| {})
}

#[test]
fn merchants_grant_gold_titles_envoys_and_trade_capacity() {
    for (name, gold, titles, envoys, trade) in [
        ("piero_de_bardi", 200, 0, 1, 0),
        ("irene_of_athens", 0, 1, 0, 0),
        ("jakob_fugger", 200, 0, 2, 0),
        ("adam_smith", 500, 1, 0, 0),
        ("john_jacob_astor", 500, 0, 2, 0),
        ("zhang_qian", 0, 0, 0, 1),
        ("ibn_fadlan", 0, 0, 0, 1),
        ("marco_polo", 0, 0, 0, 1),
        ("melitta_bentz", 0, 0, 0, 1),
    ] {
        let (mut sim, _, u) = hub(name);
        let initial = sim.state().players().get(A).unwrap().clone();
        activate(&mut sim, u);
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(
            (
                p.gold - initial.gold,
                p.governor_titles - initial.governor_titles,
                p.envoys_available - initial.envoys_available,
                p.trade_capacity - initial.trade_capacity
            ),
            (gold * 100, titles, envoys, trade),
            "{name}"
        );
        assert_eq!(
            p.units
                .iter()
                .any(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::Trader),
            name == "marco_polo"
        );
    }
}

#[test]
fn merchant_luxuries_are_permanent_copies_and_each_kind_contributes_once() {
    let r = stock_rules();
    for (name, k, n) in [
        ("john_spilsbury", ResourceKind::Toys, 1),
        ("helena_rubinstein", ResourceKind::Cosmetics, 2),
        ("levi_strauss", ResourceKind::Jeans, 2),
        ("estee_lauder", ResourceKind::Perfume, 2),
    ] {
        let (mut sim, city, u) = hub(name);
        activate(&mut sim, u);
        let sim = restore(&sim, A);
        assert_eq!(
            sim.state().players().get(A).unwrap().free_luxuries,
            vec![(k, n)]
        );
        assert_eq!(sim.state().cities().get(city).unwrap().luxury_amenities, 1);
        assert_eq!(
            r.resource(k).amenities,
            if k == ResourceKind::Perfume { 6 } else { 4 }
        );
    }
    let (mut sim, _, u) = setup("colaeus", None, |w, _| {
        w.set_resource(plot(3), ResourceKind::Wine)
    });
    let faith = sim.state().players().get(A).unwrap().faith;
    activate(&mut sim, u);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.free_luxuries, vec![(ResourceKind::Wine, 1)]);
    assert_eq!(p.faith, faith + 10000);
    assert_eq!(
        sim.state().board().resource(plot(3)),
        Some(ResourceKind::Wine)
    );
}

#[test]
fn crassus_requires_unowned_adjacent_plot_for_each_of_three_charges() {
    let (mut sim, city, u) = setup("marcus_licinius_crassus", None, |_, _| {});
    let gold = sim.state().players().get(A).unwrap().gold;
    let command = Command::Unit(UnitOrder::ActivateGreatPerson { unit: u });
    assert!(sim.validate(A, &command).is_err());
    for x in 4..=6 {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if x > 4 {
            w.break_escort(u);
        }
        w.move_unit(u, plot(x));
        w.edit_unit(u, |u| {
            u.movement = MovementPoints::ONE;
            u.has_moved = false;
            u.acted_this_turn = false;
        });
        let guard = spawn(&mut w, A, UnitKind::Warrior, x);
        w.link_escort(guard, u);
        let balance = w.state().units().get(guard).unwrap().movement;
        sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        sim.execute(A, command.clone()).unwrap();
        assert_eq!(sim.state().board().city_owner(plot(x)), Some(city));
        let soldier = sim.state().units().get(guard).unwrap();
        assert_eq!(soldier.movement, balance);
        assert_eq!(soldier.has_moved, x < 6);
        assert_eq!(soldier.escort.is_some(), x < 6);
        if x < 6 {
            let m = sim.state().units().get(u).unwrap();
            assert_eq!(m.charges, (6 - x) as u8);
            assert!(m.movement.is_zero());
            assert!(m.acted_this_turn && m.has_moved);
        }
    }
    assert!(sim.state().units().get(u).is_none());
    assert_eq!(sim.state().players().get(A).unwrap().gold, gold + 18000);
}

#[test]
fn trade_merchants_change_the_correct_endpoints() {
    let r = stock_rules();
    for name in [
        "zhang_qian",
        "marco_polo",
        "john_rockefeller",
        "raja_todar_mal",
    ] {
        let (mut sim, city, u) = setup(name, Some(DistrictRole::CommercialHub), |w, _| {
            found(w, A, 8);
            w.set_resource(plot(1), ResourceKind::Iron);
            w.set_resource(plot(14), ResourceKind::Iron);
            let reveal = r.resource(ResourceKind::Iron).reveal_tech.unwrap();
            for id in [A, B] {
                w.player_mut(id).unwrap().techs.insert(reveal.index());
            }
        });
        let other = sim.state().players().get(A).unwrap().cities[1];
        let foreign = sim.state().players().get(B).unwrap().capital;
        let yields = |s: &GameState| {
            [(foreign, city), (other, city), (city, foreign)]
                .map(|(a, b)| economy::trade::route_yields(r, s, a, b).gold)
        };
        let before = yields(sim.state());
        activate(&mut sim, u);
        let after = yields(sim.state());
        let expected = match name {
            "john_rockefeller" => [0, 200, 200],
            "raja_todar_mal" => [0, 50, 0],
            _ => [200, 0, 0],
        };
        for i in 0..3 {
            assert_eq!(after[i] - before[i], expected[i], "{name} route {i}");
        }
        if name == "john_rockefeller" {
            let mut state = sim.snapshot();
            economy::collect_strategic_resources(
                &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
                A,
            );
            assert_eq!(
                state.players().get(A).unwrap().strategic_stock[ResourceKind::Oil.index()],
                3
            );
        }
    }
}

#[test]
fn tourism_and_journalism_retirements() {
    let r = stock_rules();
    for (key, role) in [
        ("masaru_ibuka", DistrictRole::IndustrialZone),
        ("jamsetji_tata", DistrictRole::Campus),
    ] {
        let (mut sim, _, unit) = setup(key, Some(role), |_, _| {});
        let tourism =
            |s: &GameState| c6_sim::progression::culture::player_tourism_per_turn(r, s, A);
        let before = tourism(sim.state());
        activate(&mut sim, unit);
        assert_eq!(tourism(sim.state()) - before, 10);
    }
    for key in ["sarah_breedlove", "melitta_bentz", "mary_katherine_goddard"] {
        let (mut sim, _, unit) = hub(key);
        let (channel, amount) = if key == "mary_katherine_goddard" {
            (Channel::DiplomaticVisibility, 1)
        } else {
            (Channel::TradeTourismPercent, 25)
        };
        let bonus = |s: &GameState| {
            modifiers::sum_i32(
                r,
                s,
                c6_rules::TargetKind::Player,
                channel,
                &modifiers::EvalContext::for_player(A),
            )
        };
        let before = bonus(sim.state());
        activate(&mut sim, unit);
        assert_eq!(bonus(sim.state()) - before, amount);
    }
}

#[test]
fn medici_adds_two_wildcards_to_the_local_bank() {
    let r = stock_rules();
    let (mut sim, city, unit) = hub("giovanni_de_medici");
    activate(&mut sim, unit);
    let sim = restore(&sim, A);
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.has_building(BuildingKind::Market) && c.has_building(BuildingKind::Bank));
    assert_eq!(works::slots(r, c, BuildingKind::Bank), 2);
    let writer = choice(&sim, A, G::Writer).unwrap();
    let mut state = sim.snapshot();
    let existing = state.players().get(A).unwrap().gp_points[G::Writer as usize];
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .change_person_points(A, G::Writer, writer.points_cost * 100 - existing);
    let mut sim = Simulator::from_snapshot(state);
    perform(&mut sim, A, Recruit(writer.person));
    let mut state = sim.snapshot();
    let creator = *state.players().get(A).unwrap().units.last().unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .move_unit(creator, plot(3));
    let work = works::creation(r, &state, A, creator).unwrap();
    use c6_sim::state::works::{Slot, Venue};
    assert_eq!(work.slot.venue, Venue::Building(BuildingKind::Bank));
    assert_eq!(work.kind, WorkKind::Writing);
    let stage = r.wonders.iter().find(|w| w.key == "broadway").unwrap().kind;
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .complete_wonder(stage, city, plot(1));
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        A,
        Command::GreatWork(works::Order::Create {
            creator,
            slot: work.slot,
        }),
    )
    .unwrap();
    let book = Slot {
        city,
        venue: Venue::Wonder(stage),
        index: 0,
    };
    let music = Slot { index: 1, ..book };
    let bank = Slot {
        index: 1,
        ..work.slot
    };
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.can_move_work(work.slot, book));
    assert!(!view.can_move_work(work.slot, music));
    for (from, to) in [(work.slot, book), (book, bank)] {
        sim.execute(A, Command::GreatWork(works::Order::Move { from, to }))
            .unwrap();
    }
    let sim = restore(&sim, A);
    assert_eq!(sim.state().cities().get(city).unwrap().works[0].slot, bank);
}

#[test]
fn luxury_grants_prioritize_high_need_cities_without_stacking_duplicates() {
    let (sim, cities) = scenario(&[PlayerKind::Major; 2], |w| {
        let cities = [1, 5, 9, 13, 17, 21].map(|x| found(w, A, x));
        for (i, &city) in cities.iter().enumerate() {
            w.edit_city(city, |c| c.population = 1 + i as u16 * 2);
        }
        let p = w.player_mut(A).unwrap();
        p.free_luxuries = vec![(ResourceKind::Jeans, 2), (ResourceKind::Perfume, 2)];
        economy::reconcile_luxury_amenities(w);
        economy::reconcile_luxury_amenities(w);
        cities
    });
    assert_eq!(
        cities.map(|cid| sim.state().cities().get(cid).unwrap().luxury_amenities),
        [1, 1, 2, 2, 2, 2]
    );
}
#[path = "actions/babylon.rs"]
mod babylon;
