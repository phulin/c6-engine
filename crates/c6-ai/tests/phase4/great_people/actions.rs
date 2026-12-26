use super::*;
use c6_rules::{Channel, DistrictRole, Feature, WorkKind};
use c6_sim::{
    modifiers,
    progression::{great_people, works},
};

fn setup(
    name: &str,
    role: Option<DistrictRole>,
    extra: impl FnOnce(&mut WorldMut<'_>, CityId),
) -> (Simulator, CityId, UnitId) {
    let (r, _) = stock_rules();
    let (person, def) = individuals().find(|(_, i)| i.key == name).unwrap();
    let class = def.class;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 15);
        if let Some(role) = role {
            let kind = r
                .districts
                .iter()
                .find(|d| d.role == role && d.replaces.is_none())
                .unwrap()
                .kind;
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(3),
                },
            );
        }
        great_people::initialize(r, w);
        w.edit_great_people(|gp| gp.current[class as usize].as_mut().unwrap().person = person);
        let cost = w.state().great_people().offer(class).unwrap().cost;
        w.player_mut(A).unwrap().gp_points[class as usize] = cost * 100;
        extra(w, city);
        city
    });
    perform(&mut sim, A, Recruit(person));
    let mut state = sim.snapshot();
    let unit = *state.players().get(A).unwrap().units.last().unwrap();
    assert_eq!(state.great_people().individual(unit), Some(person));
    state
        .world_mut(&mut DeltaLog::new())
        .move_unit(unit, plot(3));
    let sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    (sim, city, unit)
}

fn activate(sim: &mut Simulator, unit: UnitId) {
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
    sim.execute(A, Command::ActivateGreatPerson { unit })
        .unwrap();
    assert!(sim.state().units().get(unit).is_none());
    assert!(
        sim.validate(A, &Command::ActivateGreatPerson { unit })
            .is_err()
    );
}

#[test]
fn boosts_use_the_individuals_era_range_and_specific_tech() {
    let (r, ids) = stock_rules();
    use Era::*;
    for (key, lo, hi, n, specific) in [
        ("aryabhata", Classical, Medieval, 3, None),
        ("euclid", Medieval, Medieval, 1, Some(ids.mathematics)),
        ("omar_khayyam", Medieval, Renaissance, 2, None),
        ("emilie_du_chatelet", Renaissance, Industrial, 3, None),
        ("james_young", Industrial, Modern, 2, None),
        (
            "dmitri_mendeleev",
            Industrial,
            Industrial,
            1,
            Some(ids.chemistry),
        ),
        ("alan_turing", Modern, Modern, 1, Some(ids.computers)),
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
            w.set_resource(plot(1), ids.oil)
        });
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
                .filter(|t| p.tech_boosts.contains(t.kind.index()) && (lo..=hi).contains(&t.era))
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
            assert!(p.sees_resource(r.resource(ids.oil)));
            assert!(!p.has_tech(r.resource(ids.oil).reveal_tech.unwrap()));
            assert_eq!(
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .remembered_plot(plot(1))
                    .unwrap()
                    .resource,
                ids.oil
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
    let (r, ids) = stock_rules();
    for (name, k, bonus) in [
        ("hypatia", ids.library, 100),
        ("isaac_newton", ids.university, 200),
        ("albert_einstein", ids.research_lab, 400),
    ] {
        let (mut sim, city, u) = setup(name, Some(DistrictRole::Campus), |w, c| {
            if k == ids.research_lab {
                w.add_city_building(c, k);
            }
        });
        let before = economy::city_yields(r, sim.state(), city).science;
        activate(&mut sim, u);
        let sim = restore(&sim, A);
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.has_building(k));
        let added = if k == ids.research_lab {
            0
        } else {
            assert!(c.has_building(ids.library));
            r.building(ids.library).yields.science
                + if k == ids.university {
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
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let district = w.state().board().district(plot(3)).unwrap();
        match case {
            0 => w.move_unit(unit, plot(4)),
            1 => w.edit_district(district, |d| d.kind = stock_rules().1.holy_site),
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
            sim.execute(A, Command::ActivateGreatPerson { unit })
                .is_err()
        );
        assert!(sim.state().units().get(unit).is_some());
    }
    fn w_kind() -> UnitKind {
        stock_rules().0.great_people_units[G::Scientist as usize].unwrap()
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
                        w.set_natural_wonder(plot(x), c6_core::NaturalWonderKind::new(0));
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
    let (r, _) = stock_rules();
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
    use c6_state::works::{Slot, Work};
    let (r, _) = stock_rules();
    let (sim, _, unit) = setup("mary_leakey", Some(DistrictRole::TheaterSquare), |_, _| {});
    assert!(
        sim.validate(A, &Command::ActivateGreatPerson { unit })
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
                        artifact: Some(c6_state::archaeology::Artifact {
                            kind: index,
                            origin: A,
                            turn: 0,
                            site: c6_state::archaeology::Record {
                                source: c6_state::archaeology::Source::Battle,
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
                            building,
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
    let (r, ids) = stock_rules();
    let (sim, city, unit) = setup("carl_sagan", Some(DistrictRole::Spaceport), |w, _| {
        w.player_mut(A).unwrap().techs.insert(ids.rocketry.index());
    });
    assert!(
        sim.validate(A, &Command::ActivateGreatPerson { unit })
            .is_err()
    );
    let mut state = sim.snapshot();
    state.world_mut(&mut DeltaLog::new()).edit_city(city, |c| {
        c.queue = vec![c6_state::ProductionOrder {
            item: ProductionItem::Project(ids.earth_satellite),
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
    let (_, ids) = stock_rules();
    for retire in [false, true] {
        let (mut sim, city, unit) = setup("abu_al_qasim_al_zahrawi", None, |w, _| {
            for x in [2, 6] {
                let warrior = spawn(w, A, ids.warrior, x);
                w.edit_unit(warrior, |u| u.hp = 20);
            }
        });
        if retire {
            activate(&mut sim, unit);
        }
        for command in [
            Command::ChooseTech { tech: ids.mining },
            Command::ChooseCivic {
                civic: ids.c_code_of_laws,
            },
            Command::SetProduction {
                city,
                item: ProductionItem::Unit(ids.warrior),
            },
            Command::EndTurn,
        ] {
            sim.execute(A, command).unwrap();
        }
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
    let (r, ids) = stock_rules();
    let madrasa = r
        .buildings
        .iter()
        .find(|b| b.replaces == Some(ids.university))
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
    assert!(c.has_building(madrasa.kind) && !c.has_building(ids.university));
    assert_eq!(
        economy::city_yields(r, sim.state(), city).science - before,
        r.building(ids.library).yields.science + madrasa.yields.science + 200
    );
}
