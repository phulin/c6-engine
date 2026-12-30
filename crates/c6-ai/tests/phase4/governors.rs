use super::*;
use c6_core::{DistrictKind, TechKind, UnitKind};
use c6_rules::{Channel::*, GovernorKind as G, GovernorPromotion as P, TargetKind, WorkKind};
use c6_sim::state::ProductionItem;
use c6_sim::{DiplomacyOrder, ProgressionOrder};
use c6_sim::{
    modifiers::{self, EvalContext},
    progression,
};

pub(super) fn establish(w: &mut WorldMut<'_>, city: CityId, g: G, titles: &[P], turns: u8) {
    w.edit_governors(A, |gov, posts| {
        posts[g as usize] = city;
        gov.earned[g as usize] = 1;
        for &title in titles {
            assert_eq!(title.governor(), g);
            gov.earned[g as usize] |= title.bit();
        }
        gov.sites.push((g, city, turns));
    });
}

#[test]
fn pingala_counts_every_citizen_and_doubles_local_scientist_points_after_establishment() {
    let rules = stock_rules();
    let (sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 10);
        found(w, B, 17);
        w.edit_city(city, |c| c.population = 4);
        for (id, x) in [(city, 3), (other, 11)] {
            economy::complete_item(
                w,
                id,
                ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: plot(x),
                },
            );
        }
        establish(
            w,
            city,
            G::Pingala,
            &[
                P::Researcher,
                P::Connoisseur,
                P::Grants,
                P::SpaceInitiative,
                P::Curator,
            ],
            4,
        );
        (city, other)
    });
    let mut state = sim.snapshot();
    let flat = |s: &GameState, id| {
        modifiers::sum_yields(
            rules,
            s,
            TargetKind::City,
            YieldFlat,
            &EvalContext::for_city(A, id),
        )
    };
    let before = flat(&state, city);
    let before_other = economy::city_yields(rules, &state, other);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.advance_governors(A);
    let after = flat(w.state(), city);
    assert_eq!(
        (
            after.science - before.science,
            after.culture - before.culture
        ),
        (400, 400)
    );
    assert_eq!(before_other, economy::city_yields(rules, w.state(), other));
    let mut ctx = EvalContext::for_city(A, city);
    let pct = modifiers::sum_yields(rules, w.state(), TargetKind::City, LocalYieldPercent, &ctx);
    assert_eq!((pct.science, pct.culture), (15, 15));
    assert_eq!(
        modifiers::sum_i32(
            rules,
            w.state(),
            TargetKind::City,
            SpaceProductionPercent,
            &ctx
        ),
        30
    );
    for kind in [
        WorkKind::Writing,
        WorkKind::Art,
        WorkKind::Music,
        WorkKind::Relic,
        WorkKind::Artifact,
    ] {
        ctx.city.work = Some(kind);
        assert_eq!(
            modifiers::sum_i32(rules, w.state(), TargetKind::City, WorkTourismPercent, &ctx),
            if matches!(kind, WorkKind::Relic | WorkKind::Artifact) {
                0
            } else {
                100
            }
        );
    }
    progression::great_people::settle_great_people(&mut w, A);
    assert_eq!(
        w.state().players().get(A).unwrap().gp_points
            [c6_rules::GreatPersonClass::Scientist as usize],
        300
    );
    w.unassign_governor(A, city);
    assert_eq!(flat(w.state(), city), before);
}

#[test]
fn magnus_bonuses_follow_the_destination_and_truncate_chops_before_the_local_bonus() {
    use c6_sim::BuilderAction::*;
    let rules = stock_rules();
    let (sim, (city, home, rival, builder, farmer)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let home = found(w, A, 8);
        let rival = found(w, B, 14);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Mining.index());
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Pottery.index());
        w.set_feature(plot(1), c6_rules::Feature::Woods);
        w.set_resource(plot(3), c6_core::ResourceKind::Wheat);
        (
            city,
            home,
            rival,
            spawn(w, A, UnitKind::Builder, 1),
            spawn(w, A, UnitKind::Builder, 3),
        )
    });
    let mut state = sim.snapshot();
    establish(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        city,
        G::Magnus,
        &[P::SurplusLogistics],
        5,
    );
    let bonus = |o, d| {
        economy::trade::route_yields(rules, &state, o, d).food
            - economy::trade::route_yields(rules, sim.state(), o, d).food
    };
    assert_eq!(bonus(home, city), 200);
    assert_eq!(bonus(city, home), 0);
    assert_eq!(bonus(rival, city), 0);
    assert_eq!(
        modifiers::sum_i32(
            rules,
            &state,
            TargetKind::City,
            GrowthPercent,
            &EvalContext::for_city(A, city)
        ),
        20
    );
    for (id, action) in [(builder, RemoveFeature), (farmer, HarvestResource)] {
        let amount = |s: &GameState| {
            let y = economy::actions::prepare_builder_action(rules, s, A, id, action)
                .unwrap()
                .yields;
            y.food + y.production
        };
        let base = amount(sim.state());
        assert!(base > 0);
        assert_eq!(amount(&state), (base / 100 * 150 / 100) * 100);
    }
}

#[test]
fn liang_adds_a_builder_charge_only_in_her_established_city() {
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 10);
        found(w, B, 17);
        establish(w, city, G::Liang, &[P::ZoningCommissioner], 5);
        for id in [city, other] {
            economy::complete_item(w, id, ProductionItem::Unit(UnitKind::Builder));
            let builder = w
                .state()
                .units()
                .iter()
                .filter(|(_, u)| u.kind == UnitKind::Builder)
                .last()
                .unwrap()
                .1;
            assert_eq!(
                builder.charges,
                rules.unit(UnitKind::Builder).charges + u8::from(id == city)
            );
            assert_eq!(
                modifiers::sum_i32(
                    rules,
                    w.state(),
                    TargetKind::City,
                    DistrictProductionPercent,
                    &EvalContext::for_city(A, id)
                ),
                if id == city { 20 } else { 0 }
            );
        }
    });
}

#[test]
fn reyna_and_amani_bonuses_stay_in_their_own_city() {
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 10);
        found(w, B, 17);
        w.edit_city(city, |c| c.population = 5);
        let ctx = EvalContext::for_city(A, city);
        let base = modifiers::sum_yields(rules, w.state(), TargetKind::City, YieldFlat, &ctx);
        establish(w, city, G::Reyna, &[P::Harbormaster, P::TaxCollector], 5);
        establish(w, other, G::Amani, &[P::Emissary, P::LocalInformants], 5);
        let y = modifiers::sum_yields(rules, w.state(), TargetKind::City, YieldFlat, &ctx);
        assert_eq!(y.gold - base.gold, 1000);
        let value = |id, channel| {
            modifiers::sum_i32(
                rules,
                w.state(),
                TargetKind::City,
                channel,
                &EvalContext::for_city(A, id),
            )
        };
        assert_eq!((value(city, SpyDefense), value(other, SpyDefense)), (0, 3));
        assert_eq!(
            (
                value(city, BorderGrowthPercent),
                value(other, BorderGrowthPercent)
            ),
            (20, 0)
        );
    });
}

#[test]
fn victor_strength_and_arms_race_apply_to_his_city_and_weapon_projects() {
    let rules = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        city
    });
    let strength = |state: &GameState| {
        c6_sim::combat::evaluate_city_defense(
            c6_sim::World::from_parts(rules, state, sim.runtime()),
            city,
        )
    };
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    establish(
        &mut w,
        city,
        G::Victor,
        &[P::GarrisonCommander, P::Embrasure, P::ArmsRaceProponent],
        2,
    );
    assert_eq!(strength(w.state()), strength(sim.state()));
    w.advance_governors(A);
    assert_eq!(strength(w.state()), strength(sim.state()) + 5);
    for p in &rules.projects {
        w.edit_city(city, |c| {
            c.queue.clear();
            c.queue.push(c6_sim::state::ProductionOrder {
                item: ProductionItem::Project(p.kind),
                cost: 1000,
                progress: 0,
                fraction: 0,
            });
        });
        let bonus = modifiers::sum_i32(
            rules,
            w.state(),
            TargetKind::City,
            ProjectProductionPercent,
            &EvalContext::for_city(A, city),
        );
        assert_eq!(bonus, if p.weapon.is_some() { 30 } else { 0 });
    }
}

#[test]
fn harbormaster_doubles_gold_adjacency_only_for_commercial_hubs_and_harbors() {
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.set_river(plot(1), c6_core::Direction::NorthEast);
        w.set_terrain(plot(3), Terrain::Coast, false);
        for (x, kind) in [
            (1, DistrictKind::CommercialHub),
            (3, DistrictKind::Harbor),
            (4, DistrictKind::Campus),
        ] {
            w.claim_plot_for_city(city, plot(x));
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        let before = economy::city_yields(rules, w.state(), city);
        establish(w, city, G::Reyna, &[P::Harbormaster], 5);
        let after = economy::city_yields(rules, w.state(), city);
        assert!(after.gold > before.gold);
        for (x, bonus) in [(1, 100), (3, 100), (4, 0)] {
            let mut ctx = EvalContext::for_city(A, city);
            ctx.plot.id = Some(plot(x));
            assert_eq!(
                modifiers::sum_i32(
                    rules,
                    w.state(),
                    TargetKind::City,
                    DistrictAdjacencyPercent,
                    &ctx
                ),
                bonus
            );
        }
    });
}

#[test]
fn messenger_requires_revealed_city_state_and_does_not_consume_first_envoy_bonus() {
    let rules = stock_rules();
    for revealed in [false, true] {
        let (mut sim, city) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, 21);
                let city = found(w, C, 13);
                w.set_met(A, C);
                if revealed {
                    spawn(w, A, UnitKind::Warrior, 12);
                }
                let p = w.player_mut(A).unwrap();
                p.set_governor_titles(1);
                p.set_envoys_available(1);
                p.active_policies_mut().push(
                    rules
                        .policies
                        .iter()
                        .find(|p| p.key == "diplomatic_league")
                        .unwrap()
                        .kind,
                );
                city
            },
        );
        assert!(
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::AssignGovernor {
                    governor: G::Victor,
                    city
                })
            )
            .is_err()
        );
        let assigned = sim.execute(
            A,
            Command::Progression(ProgressionOrder::AssignGovernor {
                governor: G::Amani,
                city,
            }),
        );
        if !revealed {
            assert!(assigned.is_err());
            continue;
        }
        assigned.unwrap();
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for _ in 0..5 {
            assert_eq!(w.state().effective_envoys(A, C), 0);
            w.advance_governors(A);
        }
        assert_eq!(w.state().effective_envoys(A, C), 2);
        assert_eq!(w.state().suzerain(C), None);
        assert_eq!(w.state().players().get(A).unwrap().envoys_available, 1);
        let score = w.state().players().get(A).unwrap().ages.era_score;
        c6_sim::diplomacy::apply_send_envoy(&mut w, A, C);
        assert_eq!(
            w.state().players().get(A).unwrap().ages.era_score,
            score + 2
        );
        assert_eq!(w.state().diplomacy().get(A, C).envoys_sent, 2);
        assert_eq!(w.state().effective_envoys(A, C), 4);
        assert_eq!(w.state().suzerain(C), Some(A));
    }
}

#[test]
fn puppeteer_changes_shared_sight_and_reassignment_recalls_the_levy() {
    let (mut sim, (home, warrior, city)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 13);
            w.set_met(A, C);
            w.set_met(B, C);
            w.add_envoys(A, C, 1);
            w.add_envoys(B, C, 4);
            establish(w, city, G::Amani, &[P::Affluence, P::ForeignInvestor], 5);
            w.player_mut(A).unwrap().set_governor_titles(1);
            w.player_mut(A).unwrap().set_gold(20000);
            spawn(w, C, UnitKind::Builder, 10);
            (home, spawn(w, C, UnitKind::Warrior, 14), city)
        },
    );
    let sight = |sim: &Simulator, actor| {
        PlayerView::from_simulator(sim, actor)
            .unwrap()
            .is_visible(plot(8))
    };
    assert!(!sight(&sim, A) && sight(&sim, B));
    let score = sim.state().players().get(A).unwrap().ages.era_score;
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::PromoteGovernor {
            promotion: P::Puppeteer,
        }),
    )
    .unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .effective_envoys(C),
        Some(6)
    );
    assert!(sight(&sim, A) && !sight(&sim, B));
    assert_eq!(sim.state().cities().get(city).unwrap().plots_acquired, 11);
    // The previous suzerain precludes a world first even without a stored key.
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, score);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
    )
    .unwrap();
    assert!(sim.state().units().get(warrior).is_none());
    let warrior = sim.state().diplomacy().levies()[0].units[0];
    assert_eq!(sim.state().units().get(warrior).unwrap().owner, A);
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::AssignGovernor {
            governor: G::Amani,
            city: home,
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(warrior).is_none());
    let returned = *sim.state().players().get(C).unwrap().units.last().unwrap();
    assert_eq!(
        sim.state().units().get(returned).unwrap().kind,
        UnitKind::Warrior
    );
    assert_eq!(sim.state().cities().get(city).unwrap().plots_acquired, 11);
    assert_eq!(sim.state().effective_envoys(A, C), 1);
    assert!(!sight(&sim, A) && sight(&sim, B));
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn war_expelled_ambassadors_keep_their_titles_and_capture_clears_all_postings() {
    let (sim, city) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 13);
            for id in [A, B] {
                w.set_met(id, C);
                w.add_envoys(id, C, 1);
                w.edit_governors(id, |gov, assignments| {
                    assignments[G::Amani as usize] = city;
                    gov.sites.push((G::Amani, city, 5));
                });
            }
            city
        },
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    c6_sim::diplomacy::apply_declare_war(&mut w, A, C);
    assert_eq!(w.state().effective_envoys(A, C), 0);
    assert_eq!(w.state().suzerain(C), Some(B));
    assert!(w.state().players().get(A).unwrap().has_governor(G::Amani));
    assert!(c6_sim::diplomacy::loyalty::can_assign_governor(w.state(), A, G::Amani, city).is_err());
    w.transfer_city(city, A);
    for id in [A, B] {
        let p = w.state().players().get(id).unwrap();
        assert_eq!(p.governor_at(city), None);
        assert!(p.governors.sites.is_empty());
    }
}

#[test]
fn puppeteer_alone_can_become_the_first_suzerain() {
    let (mut sim, ()) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 13);
            w.set_met(A, C);
            establish(w, city, G::Amani, &[P::Affluence, P::ForeignInvestor], 5);
            w.player_mut(A).unwrap().set_governor_titles(1);
        },
    );
    let score = sim.state().players().get(A).unwrap().ages.era_score;
    assert_eq!(sim.state().suzerain(C), None);
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::PromoteGovernor {
            promotion: P::Puppeteer,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().suzerain(C), Some(A));
    assert_eq!(
        sim.state().players().get(A).unwrap().ages.era_score,
        score + 2
    );
}

#[test]
fn self_play_governors_fill_vacancies_without_displacing_each_other() {
    use c6_ai::{HeuristicPolicy, Policy};
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 2);
        let second = found(w, A, 10);
        found(w, B, 18);
        w.player_mut(A).unwrap().set_governor_titles(3);
        (first, second)
    });
    let mut policy = HeuristicPolicy::new();
    let mut rng = c6_core::Rng::from_seed(17);
    let mut postings = Vec::new();
    for _ in 0..16 {
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let cmd = policy.choose_command(&view, &mut rng);
        if cmd == Command::EndTurn {
            assert_eq!(postings, [first, second]);
            assert_eq!(view.player().governor_titles, 1);
            return;
        }
        if let Command::Progression(ProgressionOrder::AssignGovernor { city, .. }) = &cmd {
            assert!(view.player().governor_at(*city).is_none());
            postings.push(*city);
        }
        sim.execute(A, cmd).unwrap();
    }
    panic!("governor assignment prevented the activation from finishing");
}

#[path = "governors/postings.rs"]
mod postings;
