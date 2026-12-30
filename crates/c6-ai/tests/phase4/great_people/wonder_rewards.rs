//! Directed completion and ownership changes with the stock Trajan/Qin traits.
use super::*;
use c6_core::WonderKind;
use c6_core::{CivicKind, ProjectKind, TechKind, UnitKind};
use c6_rules::DistrictRole;
use c6_sim::state::{ProductionOrder, WonderSite, income::TICK};

fn activation(unit: UnitId, name: &str) -> GameEvent {
    let (person, def) = individuals().find(|(_, d)| d.key == name).unwrap();
    GameEvent::GreatPersonActivated {
        unit,
        class: def.class,
        person,
    }
}

const POINT: i64 = 256 * TICK;

// The two free border claims precede the wonder-specific rewards.
fn acquired(city: CityId, id: u32) -> GameEvent {
    GameEvent::CityPlot(c6_sim::state::reports::CityPlotReport {
        player: A,
        city,
        plot: PlotId::new(id),
        change: c6_sim::state::reports::CityPlotChange::Acquired,
    })
}

fn moment(points: u32, total: u32) -> GameEvent {
    GameEvent::EraScoreAwarded {
        player: A,
        points,
        total,
        dedication: None,
    }
}

fn wonder(name: &str) -> WonderKind {
    stock_rules()
        .wonders
        .iter()
        .find(|d| d.key == name)
        .unwrap()
        .kind
}

fn leaders(w: &mut WorldMut<'_>) {
    for (actor, leader) in [(A, Leader::Trajan), (B, Leader::QinShiHuang)] {
        let mut p = w.player_mut(actor).unwrap();
        p.set_leader(Some(leader));
        p.set_human_difficulty(Some(Difficulty::Prince));
    }
}

fn finish(w: &mut WorldMut<'_>, city: CityId, kind: WonderKind, x: u32) {
    economy::complete_item(
        w,
        city,
        ProductionItem::Wonder {
            kind,
            plot: plot(x),
        },
    );
}

fn near_completion(w: &mut WorldMut<'_>, city: CityId, kind: WonderKind) {
    let def = stock_rules().wonder(kind);
    let cost = def.cost * 100;
    // Even a reserved site must be unlocked when Eiffel contributes.
    if let Some(civic) = def.prereq_civic {
        w.player_mut(A).unwrap().insert_civic(civic);
    }
    if let Some(tech) = def.prereq_tech {
        w.player_mut(A).unwrap().insert_tech(tech);
    }
    w.place_wonder_site(WonderSite {
        city,
        kind,
        plot: plot(3),
        connections: [None; 2],
    });
    w.edit_city(city, |c| {
        c.queue = vec![ProductionOrder {
            item: ProductionItem::Wonder {
                kind,
                plot: plot(3),
            },
            cost,
            progress: cost - 100,
            fraction: 0,
        }]
    });
}

#[test]
fn oxford_draws_without_replacement_and_reports_nested_inspiration_in_draw_order() {
    let r = stock_rules();
    let civic = CivicKind::GamesAndRecreation;
    let (mut sim, city, unit) = actions::setup("gustave_eiffel", None, |w, city| {
        leaders(w);
        near_completion(w, city, wonder("oxford_university"));
        let mut p = w.player_mut(A).unwrap();
        for d in &r.techs {
            if ![TechKind::Construction, TechKind::Writing].contains(&d.kind) {
                p.insert_tech(d.kind);
            }
        }
        p.insert_civic(CivicKind::DramaAndPoetry);
        p.set_current_tech(Some(TechKind::Construction));
        p.set_current_civic(Some(civic));
        p.set_tech_progress_precise(TechKind::Construction.index(), TICK);
        p.set_civic_progress_precise(civic.index(), 132 * POINT - TICK);
        p.set_science_overflow_precise(3 * TICK);
        p.set_culture_overflow_precise(5 * TICK);
        p.set_lifetime_culture_precise(132 * POINT - TICK);
    });
    let mut rng = sim.state().rng().gameplay;
    // Two free border plots are selected before the technology rewards.
    rng.draw_index(1);
    rng.draw_index(1);
    let mut pool = [TechKind::Writing, TechKind::Construction];
    pool.sort_by_key(|&t| r.tech(t).collection_index);
    if rng.draw_index(2) == 1 {
        pool.swap(0, 1);
    }
    rng.draw_index(1);
    let item = ProductionItem::Wonder {
        kind: wonder("oxford_university"),
        plot: plot(3),
    };
    let mut expected = vec![
        activation(unit, "gustave_eiffel"),
        GameEvent::ProductionCompleted { city, item },
    ];
    expected.extend([acquired(city, 49), acquired(city, 123)]);
    for tech in pool {
        if tech == TechKind::Construction {
            expected.push(GameEvent::ResearchBoosted {
                player: A,
                reward: c6_rules::boosts::Reward::Inspiration(civic),
                progress_before: 131,
            });
            expected.push(GameEvent::CivicCompleted { player: A, civic });
        }
        expected.push(GameEvent::TechCompleted { player: A, tech });
    }
    let report = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    expected.push(moment(4, 5));
    assert_eq!(report.events, expected);
    assert_eq!(sim.state().rng().gameplay, rng);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.lifetime_culture_precise(), 132 * POINT);
    assert_eq!(
        (p.science_overflow_precise(), p.culture_overflow_precise()),
        (3 * TICK, 5 * TICK)
    );
    assert_eq!(p.tech_progress_precise(TechKind::Construction.index()), 0);
    assert_eq!((p.current_tech, p.current_civic), (None, None));
}

#[test]
fn bolshoi_grants_only_initially_available_civics_and_preserves_fractional_bank() {
    let r = stock_rules();
    let boosts = r.boosts.as_ref().unwrap();
    let (mut sim, city, unit) = actions::setup("gustave_eiffel", None, |w, city| {
        leaders(w);
        near_completion(w, city, wonder("bolshoi_theatre"));
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(CivicKind::DramaAndPoetry);
        p.set_current_civic(Some(CivicKind::CodeOfLaws));
        p.set_civic_progress_precise(CivicKind::CodeOfLaws.index(), TICK);
        p.set_culture_overflow_precise(7 * TICK);
        p.set_lifetime_culture_precise(3 * TICK);
    });
    let events = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap()
        .events;
    assert_eq!(
        &events[..],
        &[
            activation(unit, "gustave_eiffel"),
            GameEvent::ProductionCompleted {
                city,
                item: ProductionItem::Wonder {
                    kind: wonder("bolshoi_theatre"),
                    plot: plot(3)
                },
            },
            acquired(city, 49),
            acquired(city, 123),
            GameEvent::CivicCompleted {
                player: A,
                civic: CivicKind::CodeOfLaws
            },
            GameEvent::ResearchBoosted {
                player: A,
                reward: c6_rules::boosts::Reward::Eureka(boosts.industrial_wonder),
                progress_before: 0
            },
            GameEvent::ResearchBoosted {
                player: A,
                reward: c6_rules::boosts::Reward::Eureka(boosts.classical_wonder),
                progress_before: 0
            },
            moment(4, 5)
        ]
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.lifetime_culture_precise(), 20 * POINT + 2 * TICK);
    assert_eq!(p.culture_overflow_precise(), 7 * TICK);
}

#[test]
fn colossus_and_marco_polo_both_create_traders_in_the_occupied_city() {
    let (mut sim, city, unit) = actions::setup(
        "marco_polo",
        Some(DistrictRole::CommercialHub),
        |w, city| {
            leaders(w);
            spawn(w, A, UnitKind::Trader, 2);
            finish(w, city, wonder("colossus"), 1);
        },
    );
    actions::activate(&mut sim, unit);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.unit_built_count(UnitKind::Trader), 2);
    let center = sim.state().cities().get(city).unwrap().plot;
    assert_eq!(
        sim.state()
            .units()
            .iter()
            .filter(|(_, u)| u.kind == UnitKind::Trader && u.plot == center)
            .count(),
        3
    );
}

#[test]
fn big_ben_and_oracle_leave_exact_change_after_patronage_and_no_grants_on_reacquisition() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        leaders(w);
        let city = found(w, A, 2);
        found(w, B, 15);
        c6_sim::progression::great_people::initialize(w);
        let mut p = w.player_mut(A).unwrap();
        p.set_gold_precise(2000 * POINT + 3 * TICK);
        p.set_faith_precise(2000 * POINT + 7 * TICK);
        finish(w, city, wonder("big_ben"), 3);
        finish(w, city, WonderKind::Oracle, 1);
        city
    });
    let mut sim = restore(&sim, A);
    let scientist = choice(&sim, A, G::Scientist).unwrap();
    let merchant = choice(&sim, A, G::Merchant).unwrap();
    perform(&mut sim, A, Patronize(scientist.person, Gold));
    perform(&mut sim, A, Patronize(merchant.person, Faith));
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for owner in [B, A] {
        w.transfer_city(city, owner);
        let rng = *w.state().rng();
        let before = w.state().players().get(owner).unwrap().gold_precise();
        finish(&mut w, city, wonder("big_ben"), 3);
        assert_eq!(w.state().rng(), &rng);
        assert_eq!(
            w.state().players().get(owner).unwrap().gold_precise(),
            before
        );
    }
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        p.gold_precise(),
        (3000 - i64::from(scientist.gold_cost.unwrap())) * POINT + 4 * TICK
    );
    assert_eq!(
        p.faith_precise(),
        (2000 - i64::from(merchant.faith_cost.unwrap())) * POINT + 7 * TICK
    );
}

#[test]
fn instant_great_person_grants_saturate_at_the_last_q8_tick() {
    let max = i64::from(i32::MAX) * TICK;
    for (name, role) in [
        ("hildegard_of_bingen", DistrictRole::HolySite),
        ("adam_smith", DistrictRole::CommercialHub),
    ] {
        let (mut sim, _, unit) = actions::setup(name, Some(role), |w, _| {
            leaders(w);
            let mut p = w.player_mut(A).unwrap();
            p.set_gold_precise(max - TICK);
            p.set_faith_precise(max - TICK);
        });
        actions::activate(&mut sim, unit);
        let p = sim.state().players().get(A).unwrap();
        let expected = if role == DistrictRole::HolySite {
            (max - TICK, max)
        } else {
            (max, max - TICK)
        };
        assert_eq!((p.gold_precise(), p.faith_precise()), expected);
    }
}

#[test]
fn korolev_moon_landing_reports_one_civic_and_replaces_overflow_by_the_exact_excess() {
    let r = stock_rules();
    let (mut sim, city, unit) =
        actions::setup("sergei_korolev", Some(DistrictRole::Spaceport), |w, _| {
            leaders(w);
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(r.project(ProjectKind::MoonLanding).prereq_tech.unwrap());
            p.space_mut().space_stage = 1;
            p.set_current_civic(Some(CivicKind::CodeOfLaws));
            p.set_civic_progress_precise(CivicKind::CodeOfLaws.index(), 20 * POINT - TICK);
            p.set_lifetime_culture_precise(7 * TICK);
            p.set_culture_overflow_precise(3 * TICK);
        });
    let item = ProductionItem::Project(ProjectKind::MoonLanding);
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let rate =
        economy::treasury::income_with_production(r, sim.state(), A, |_, _, _, _| {}).science;
    let report = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    assert_eq!(
        report.events,
        vec![
            activation(unit, "sergei_korolev"),
            GameEvent::ProductionCompleted { city, item },
            GameEvent::CivicCompleted {
                player: A,
                civic: CivicKind::CodeOfLaws
            },
            moment(4, 5)
        ]
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(
        p.culture_overflow_precise(),
        (rate * 10 / 256) * POINT - TICK
    );
    assert_eq!(p.lifetime_culture_precise(), 8 * TICK);
}

#[test]
fn great_library_finishes_boosts_in_era_and_collection_order_without_random_draws() {
    let r = stock_rules();
    let (mut sim, city, unit) = actions::setup("gustave_eiffel", None, |w, city| {
        leaders(w);
        near_completion(w, city, wonder("great_library"));
        let mut p = w.player_mut(A).unwrap();
        for tech in r
            .techs
            .iter()
            .filter(|d| d.era <= Era::Classical && d.has_boost)
        {
            let cost = c6_sim::progression::scaled_research_cost(tech.cost, tech.era, Era::Ancient);
            p.set_tech_progress_precise(tech.kind.index(), i64::from(cost) * 64 - TICK);
        }
    });
    let mut rng = sim.state().rng().gameplay;
    rng.draw_index(1);
    rng.draw_index(1);
    let p = sim.state().players().get(A).unwrap();
    let mut pending: Vec<_> = r
        .techs
        .iter()
        .filter(|d| {
            d.era <= Era::Classical && d.has_boost && !p.tech_boosts.contains(d.kind.index())
        })
        .collect();
    pending.sort_by_key(|d| (d.era, d.collection_index));
    let mut expected = vec![
        activation(unit, "gustave_eiffel"),
        GameEvent::ProductionCompleted {
            city,
            item: ProductionItem::Wonder {
                kind: wonder("great_library"),
                plot: plot(3),
            },
        },
    ];
    expected.extend([acquired(city, 49), acquired(city, 123)]);
    let mut first = true;
    for d in pending {
        expected.push(GameEvent::ResearchBoosted {
            player: A,
            reward: c6_rules::boosts::Reward::Eureka(d.kind),
            progress_before: (p.tech_progress_precise(d.kind.index()) / POINT) as i32,
        });
        if d.kind == TechKind::Construction {
            expected.push(GameEvent::ResearchBoosted {
                player: A,
                reward: c6_rules::boosts::Reward::Inspiration(CivicKind::GamesAndRecreation),
                progress_before: 0,
            });
        }
        if d.era == Era::Classical && first {
            expected.push(moment(2, 3));
            first = false;
        }
        expected.push(GameEvent::TechCompleted {
            player: A,
            tech: d.kind,
        });
    }
    let boosts = r.boosts.as_ref().unwrap();
    expected.push(GameEvent::ResearchBoosted {
        player: A,
        reward: c6_rules::boosts::Reward::Inspiration(boosts.wonder),
        progress_before: 0,
    });
    expected.push(GameEvent::ResearchBoosted {
        player: A,
        reward: c6_rules::boosts::Reward::Eureka(boosts.classical_wonder),
        progress_before: 0,
    });
    expected.push(moment(4, 7));
    let report = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    assert_eq!(report.events, expected);
    assert_eq!(sim.state().rng().gameplay, rng);
}

#[test]
fn galileo_banks_later_tiles_after_a_single_completion_without_losing_a_tick() {
    let (mut sim, _, unit) = actions::setup("galileo_galilei", None, |w, _| {
        leaders(w);
        w.set_terrain(plot(4), Terrain::Mountain, false);
        w.set_terrain(
            PlotId::new(plot(3).index() as u32 + 24),
            Terrain::Mountain,
            false,
        );
        let mut p = w.player_mut(A).unwrap();
        p.set_current_tech(Some(TechKind::Mining));
        p.set_tech_progress_precise(TechKind::Mining.index(), 25 * POINT - TICK);
        p.set_science_overflow_precise(19 * TICK);
    });
    let report = sim
        .execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    assert_eq!(
        report.events,
        vec![
            activation(unit, "galileo_galilei"),
            GameEvent::TechCompleted {
                player: A,
                tech: TechKind::Mining
            }
        ]
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.science_overflow_precise(), 500 * POINT - TICK);
    assert_eq!(p.tech_progress_precise(TechKind::Mining.index()), 0);
}
