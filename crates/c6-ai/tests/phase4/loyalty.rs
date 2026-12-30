use super::*;
use c6_sim::CityOrder;
use c6_sim::diplomacy::loyalty::{loyalty_per_turn_q8, settle_city_loyalty};

fn delta(sim: &Simulator, id: CityId) -> i32 {
    loyalty_per_turn_q8(sim.world(), id)
}

#[test]
fn pressure_requires_contact_and_interpolates_in_fixed_point() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, B, 6);
        w.edit_city(other, |c| c.population = 2);
        city
    });
    assert_eq!(delta(&sim, city), 20 * 256);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(A, B);
    // Four remote citizens at distance four exert 4 * 153 ticks against
    // 512 local ticks. The ratio is 306 and the interpolation factor is 25.
    assert_eq!(
        loyalty_per_turn_q8(
            c6_sim::World::from_parts(sim.rules(), w.state(), sim.runtime()),
            city
        ),
        -500
    );
    w.edit_city(city, |c| c.loyalty = 2);
    assert!(!settle_city_loyalty(&mut w, city));
    let mut saved: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(saved.cities().get(city).unwrap().loyalty_q8(), 12);
    {
        use c6_sim::diplomacy::loyalty::LoyaltyTrend;
        let mut changed = saved.clone();
        let other = changed.players().get(B).unwrap().capital;
        changed
            .world_mut(&mut context)
            .edit_city(other, |c| c.population = 1);
        let sim = Simulator::from_snapshot(changed);
        let owner = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            owner.loyalty_trend(city),
            Some(LoyaltyTrend::Losing { turns: 1 })
        );
        assert!(matches!(
            owner.current_loyalty_trend(city),
            Some(LoyaltyTrend::Gaining { .. })
        ));
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .loyalty_trend(city),
            None
        );
    }
    assert_eq!(
        saved.cities().get(city).unwrap().identity.last_change_q8,
        -500
    );
    assert!(settle_city_loyalty(
        &mut saved.world_mut(&mut context),
        city
    ));
}

#[test]
fn garrisons_only_add_granted_bonuses_and_the_cap_is_on_population() {
    for (policy, occupation, bonus) in [
        (None, false, 0),
        (Some("limitanei"), false, 2),
        (Some("martial_law"), true, 12),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            spawn(w, A, stock_rules().1.warrior, 2);
            w.edit_city(city, |c| c.occupied = occupation);
            if let Some(key) = policy {
                let kind = stock_rules()
                    .0
                    .policies
                    .iter()
                    .find(|p| p.key == key)
                    .unwrap()
                    .kind;
                w.player_mut(A).unwrap().active_policies_mut().push(kind);
            }
            city
        });
        assert_eq!(delta(&sim, city), (20 + bonus) * 256, "{policy:?}");
    }
}

#[test]
fn city_state_uses_the_highest_envoy_count() {
    let (sim, city) = scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let city = found(w, A, 2);
            found(w, B, 13);
            found(w, C, 19);
            w.add_envoys(B, A, 3);
            w.add_envoys(C, A, 5);
            city
        },
    );
    assert_eq!(delta(&sim, city), 50 * 256);
}

const D: PlayerId = PlayerId::new(3);
fn accession(previous: i64) -> (Simulator, CityId) {
    let (mut sim, city) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::FreeCities,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            found(w, A, 21);
            let city = found(w, B, 10);
            // Neither tree needs a decision after the last city leaves.
            let ids = stock_rules().1;
            let mut p = w.player_mut(B).unwrap();
            p.set_current_tech(Some(ids.mining));
            p.set_current_civic(Some(ids.c_code_of_laws));
            drop(p);
            for (owner, x) in [(C, 6), (D, 14)] {
                let other = found(w, owner, x);
                w.edit_city(other, |c| c.population = 10);
                w.set_met(B, owner);
            }
            w.edit_city(city, |c| {
                c.loyalty = 1;
                if previous > 0 {
                    c.identity.accumulated.push((C, previous));
                }
            });
            city
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    (sim, city)
}

#[test]
fn tied_free_city_stays_independent_and_accumulates_both_identities() {
    let (sim, city) = accession(0);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.owner, B);
    assert_eq!(c.loyalty_q8(), 0);
    assert_eq!(c.identity.accumulated, [(C, 3060), (D, 3060)]);
    assert!(sim.state().pending_capture().is_none());
}

#[test]
fn one_tick_breaks_a_tie_and_rejecting_preserves_other_influence() {
    let (sim, city) = accession(1);
    assert_eq!(sim.state().active_player(), C);
    assert_eq!(sim.state().cities().get(city).unwrap().owner, C);
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(
        view.legal_dispositions(city).collect::<Vec<_>>(),
        [Choice::Keep, Choice::Reject]
    );
    let mut branch = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    branch
        .execute(
            C,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Reject,
            }),
        )
        .unwrap();
    let c = branch.state().cities().get(city).unwrap();
    assert_eq!(c.owner, B);
    assert_eq!(c.loyalty_q8(), 100 * 256);
    assert!(c.identity.rejected.contains(C.index()));
    assert_eq!(c.identity.accumulated, [(D, 3060)]);
    assert!(branch.state().pending_capture().is_none());
    let score = |sim: &Simulator| sim.state().players().get(C).unwrap().ages.era_score;
    assert_eq!(score(&branch), score(&sim));
    let baseline = score(&sim);
    let mut keep = sim;
    keep.execute(
        C,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    assert_eq!(score(&keep), baseline + 2);
}

#[test]
fn eleanor_can_receive_two_rebellions_directly_in_city_order() {
    let (mut sim, cities) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            found(w, A, 21);
            let cities = [found(w, B, 6), found(w, B, 14)];
            w.player_mut(C)
                .unwrap()
                .set_leader(Some(c6_rules::Leader::EleanorFrance));
            let rival = found(w, C, 10);
            w.edit_city(rival, |c| c.population = 30);
            w.set_met(B, C);
            found(w, D, 2);
            for id in cities {
                w.edit_city(id, |c| c.loyalty = 1);
            }
            cities
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.state().players().slot_count(), 4);
    assert_eq!(sim.state().active_player(), C);
    for city in cities {
        assert_eq!(sim.state().pending_capture().unwrap().city, city);
        sim.execute(
            C,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Keep,
            }),
        )
        .unwrap();
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.owner, C);
        assert!(!c.occupied);
        assert!(c.identity.rebelled_from.is_none());
    }
    assert!(sim.state().pending_capture().is_none());
}

#[test]
fn grievances_are_net_and_capped_in_q8_even_after_occupation() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.edit_city(city, |c| c.original_owner = B);
        city
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let raw = |s: &GameState| {
        loyalty_per_turn_q8(
            c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
            city,
        )
    };
    let baseline = raw(w.state());
    w.add_grievances(A, B, 123);
    w.add_grievances(B, A, 100);
    assert_eq!(raw(w.state()), baseline - 23 * 6);
    w.add_grievances(A, B, 600);
    assert_eq!(raw(w.state()), baseline - 10 * 256);
    w.add_grievances(B, A, 800);
    assert_eq!(raw(w.state()), baseline);
}

#[test]
fn dido_only_protects_founded_coastal_cities_on_the_home_continent() {
    for (continent, coastal, founder, protected) in [
        (1, true, A, true),
        (2, true, A, false),
        (1, false, A, false),
        (1, true, B, false),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            w.player_mut(A)
                .unwrap()
                .set_leader(Some(c6_rules::Leader::Dido));
            w.set_continent(plot(2), 1);
            w.set_continent(plot(10), continent);
            if coastal {
                w.set_terrain(plot(11), Terrain::Coast, false);
            }
            found(w, A, 2);
            let city = found(w, A, 10);
            let other = found(w, B, 14);
            w.edit_city(other, |c| c.population = 30);
            w.set_met(A, B);
            w.edit_city(city, |c| {
                c.original_owner = founder;
                c.loyalty = 1;
            });
            city
        });
        let mut state = sim.snapshot();
        let rebel = settle_city_loyalty(
            &mut state.world_with_rules(sim.rules(), &mut c6_sim::SimRuntime::setup()),
            city,
        );
        assert_eq!(rebel, !protected);
        if protected {
            use c6_sim::diplomacy::loyalty::LoyaltyTrend;
            let owner = PlayerView::from_simulator(&sim, A).unwrap();
            let rival = PlayerView::from_simulator(&sim, B).unwrap();
            assert_eq!(owner.current_loyalty_rate_q8(city), Some(0));
            assert_eq!(
                owner.current_loyalty_trend(city),
                Some(LoyaltyTrend::Stable)
            );
            assert_eq!(rival.current_loyalty_trend(city), None);
            // Restore 99, then retain that change on a zero-delta turn.
            settle_city_loyalty(
                &mut state.world_with_rules(sim.rules(), &mut c6_sim::SimRuntime::setup()),
                city,
            );
            assert_eq!(
                state.cities().get(city).unwrap().identity.last_change_q8,
                99 * 256
            );
        }
        assert_eq!(
            state.cities().get(city).unwrap().loyalty_q8(),
            if protected { 100 * 256 } else { 0 }
        );
    }
}

#[test]
fn majority_religion_tracks_the_founder_and_starvation_adds_a_separate_penalty() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.player_mut(A)
            .unwrap()
            .set_religion(Some(c6_core::ReligionId::new(0)));
        city
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let raw = |s: &GameState| {
        loyalty_per_turn_q8(
            c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
            city,
        )
    };
    let baseline = raw(w.state());
    for (id, change) in [(0, 3), (1, -3)] {
        w.edit_city(city, |c| {
            c.faiths.clear();
            c.add_religion_pressure(c6_core::ReligionId::new(id), 100);
        });
        assert_eq!(raw(w.state()), baseline + change * 256);
    }
    w.edit_city(city, |c| {
        c.faiths.clear();
        c.population = 2;
        c.worked_plots.clear();
    });
    assert!(economy::city_yields(sim.rules(), w.state(), city).food < 400);
    assert_eq!(raw(w.state()), baseline - 4 * 256);
}

#[test]
fn bread_and_circuses_uses_only_the_active_order_and_refreshes_cost_at_completion() {
    use c6_sim::state::{ProductionItem, ProductionOrder};
    let (rules, ids) = stock_rules();
    for (key, water) in [
        ("bread_and_circuses", false),
        ("water_bread_and_circuses", true),
    ] {
        let project = rules.projects.iter().find(|p| p.key == key).unwrap();
        let item = ProductionItem::Project(project.kind);
        let (sim, (local, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
            let local = found(w, A, 2);
            let rival = found(w, B, 7);
            w.edit_city(local, |c| {
                c.population = 2;
                c.set_loyalty_q8(51 * 256 + 123);
            });
            w.set_met(A, B);
            assert!(economy::can_produce(rules, w.state(), local, item).is_err());
            if water {
                w.set_terrain(plot(3), Terrain::Coast, false);
            }
            w.insert_district(c6_sim::state::District {
                id: c6_core::DistrictId::NONE,
                city: local,
                kind: project.district,
                plot: plot(3),
                completed: true,
                pillaged: false,
                hp: 0,
                max_hp: 0,
                outer_hp: 0,
                outer_max_hp: 0,
                construction_cost: 0,
                suspended_progress: 0,
                suspended_fraction: 0,
                repair_air_slots: 0,
                extra_regional_range: 0,
                extra_regional_production: 0,
                extra_regional_entertainment: 0,
                strikes_remaining: 0,
                last_damage_turn: None,
            });
            (local, rival)
        });
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        economy::can_produce(rules, w.state(), local, item).unwrap();
        let cost = economy::production_cost_hundredths(rules, w.state(), A, item);
        assert_eq!(cost, 2500);
        w.edit_city(local, |c| {
            c.queue.push(ProductionOrder {
                item: ProductionItem::Unit(ids.warrior),
                progress: 0,
                fraction: 0,
                cost: 4000,
            });
            c.queue.push(ProductionOrder {
                item,
                progress: 0,
                fraction: 0,
                cost,
            });
        });
        let raw = |s: &GameState| {
            loyalty_per_turn_q8(c6_sim::World::from_parts(rules, s, sim.runtime()), rival)
        };
        assert_eq!(raw(w.state()), 0);
        w.edit_city(local, |c| {
            c.queue.remove(0);
        });
        // Two capital citizens plus the active project's extra point per citizen.
        assert_eq!(raw(w.state()), -5 * 256);
        w.player_mut(A)
            .unwrap()
            .insert_civic(c6_core::CivicKind::new(0));
        assert_eq!(
            economy::production_cost_hundredths(rules, w.state(), A, item),
            2800
        );
        assert_eq!(economy::credit_production(&mut w, local, 2500), None);
        assert_eq!(economy::credit_production(&mut w, local, 300), Some(item));
        assert_eq!(
            w.state().cities().get(local).unwrap().loyalty_q8(),
            71 * 256 + 123
        );
        assert_eq!(raw(w.state()), 0);
        economy::can_produce(rules, w.state(), local, item).unwrap();
        economy::complete_item(&mut w, local, item);
        economy::complete_item(&mut w, local, item);
        assert_eq!(
            w.state().cities().get(local).unwrap().loyalty_q8(),
            100 * 256
        );
    }
}

#[test]
fn garrison_commander_includes_own_city_and_the_tenth_ring_only_when_established() {
    use c6_rules::{GovernorKind::Victor, GovernorPromotion::GarrisonCommander};
    for (distance, bonus) in [(10, 4), (11, 0)] {
        let (sim, (post, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            let post = found(w, A, 1);
            let other = found(w, A, 1 + distance);
            found(w, B, 21);
            w.edit_governors(A, |gov, assignments| {
                assignments[Victor as usize] = post;
                gov.earned[Victor as usize] = 1 | GarrisonCommander.bit();
                gov.sites.push((Victor, post, 2));
            });
            (post, other)
        });
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .advance_governors(A);
        for (city, points) in [(post, 4), (other, bonus)] {
            let after = loyalty_per_turn_q8(
                c6_sim::World::from_parts(sim.rules(), &state, sim.runtime()),
                city,
            );
            assert_eq!(after - delta(&sim, city), points * 256);
        }
    }
}

#[test]
fn visiting_emissary_credits_governor_owner_and_respects_rejection_and_liberation() {
    use c6_rules::{GovernorKind::Amani, GovernorPromotion::Emissary};
    let free = PlayerId::new(3);
    let (sim, (post, city)) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::FreeCities,
        ],
        |w| {
            found(w, A, 1);
            found(w, B, 16);
            let post = found(w, C, 11);
            let city = found(w, free, 21);
            w.edit_city(city, |c| c.loyalty = 50);
            w.edit_governors(A, |gov, assignments| {
                assignments[Amani as usize] = post;
                gov.earned[Amani as usize] = 1 | Emissary.bit();
                gov.sites.push((Amani, post, 4));
            });
            (post, city)
        },
    );
    for mode in 0..3 {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.advance_governors(A);
        if mode == 1 {
            w.edit_city(city, |c| {
                c.identity.rejected.insert(A.index());
            });
        }
        if mode == 2 {
            w.edit_city(city, |c| c.identity.liberator = Some(A));
        }
        let after = loyalty_per_turn_q8(
            c6_sim::World::from_parts(sim.rules(), w.state(), sim.runtime()),
            city,
        );
        let expected = if mode == 0 { 2 * 256 } else { 0 };
        assert_eq!(delta(&sim, city) - after, expected);
        // In the host city two virtual envoys give +4, Emissary gives -2.
        assert_eq!(
            loyalty_per_turn_q8(
                c6_sim::World::from_parts(sim.rules(), w.state(), sim.runtime()),
                post
            ) - delta(&sim, post),
            2 * 256
        );
        settle_city_loyalty(&mut w, city);
        let accumulated = &w.state().cities().get(city).unwrap().identity.accumulated;
        assert_eq!(
            accumulated
                .iter()
                .find(|(id, _)| *id == A)
                .map_or(0, |x| x.1),
            i64::from(expected)
        );
    }
}

#[test]
fn a_loyalty_transfer_only_ejects_the_visitors_the_new_owner_would_block() {
    let ids = stock_rules().1;
    for enforce in [false, true] {
        let (mut sim, (city, guard)) = scenario(
            &[
                PlayerKind::CityState,
                PlayerKind::FreeCities,
                PlayerKind::Major,
                PlayerKind::Major,
            ],
            |w| {
                found(w, A, 21);
                let city = found(w, B, 10);
                w.edit_city(city, |c| c.loyalty = 1);
                let rival = found(w, C, 6);
                w.edit_city(rival, |c| c.population = 25);
                found(w, D, 18);
                w.set_met(B, C);
                w.set_met(C, D);
                if enforce {
                    w.player_mut(C).unwrap().insert_civic(ids.c_early_empire);
                }
                let guard = spawn(w, D, ids.warrior, 11);
                w.edit_unit(guard, |u| u.standing_order = StandingOrder::Sleep);
                (city, guard)
            },
        );
        sim.execute(A, Command::EndTurn).unwrap();
        let s = sim.state();
        assert_eq!(s.cities().get(city).unwrap().owner, C);
        let u = s.units().get(guard).unwrap();
        assert_eq!(u.plot != plot(11), enforce);
        assert_eq!(
            u.standing_order,
            if enforce {
                StandingOrder::None
            } else {
                StandingOrder::Sleep
            }
        );
    }
}

#[test]
fn loyalty_warning_remembers_direction_across_reloads_and_governor_moves() {
    use c6_rules::GovernorKind::Pingala;
    use c6_sim::diplomacy::loyalty::apply_assign_governor;
    let (sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, B, 6);
        w.edit_city(other, |c| c.population = 2);
        w.set_met(A, B);
        (city, other)
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let tick = |s: &mut GameState, context: &mut c6_sim::SimRuntime| {
        context.clear_reports();
        assert!(!settle_city_loyalty(&mut s.world_mut(context), city));
        context.reports().cities.as_slice()
            .iter()
            .filter(
                |d| matches!(d,c6_sim::state::Report::CityLosingLoyalty{player:A,city:id} if *id==city),
            )
            .count()
    };
    assert_eq!(tick(&mut s, &mut context), 1);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(tick(&mut s, &mut context), 0);
    let mut w = s.world_mut(&mut context);
    // A garrison or governor can end a downward trend between activations.
    w.player_mut(A).unwrap().set_governor_titles(1);
    apply_assign_governor(&mut w, A, Pingala, city);
    let c = s.cities().get(city).unwrap();
    assert!(!c.identity.trend.losing());
    assert_eq!(c.identity.last_change_q8, -500);
    s.world_mut(&mut context)
        .edit_city(other, |c| c.population = 8);
    assert_eq!(tick(&mut s, &mut context), 1);
    let loss = -s.cities().get(city).unwrap().identity.last_change_q8;
    s.world_mut(&mut context)
        .edit_city(city, |c| c.set_loyalty_q8(25 * 256 + loss));
    assert_eq!(tick(&mut s, &mut context), 1);
    assert_eq!(s.cities().get(city).unwrap().loyalty_q8(), 25 * 256);
    assert_eq!(tick(&mut s, &mut context), 0);
}

#[test]
fn loyalty_warning_is_private_to_the_current_owner_until_activation_or_transfer() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, B, 6);
        w.edit_city(other, |c| c.population = 2);
        w.set_met(A, B);
        w.edit_city(city, |c| c.loyalty = 26);
        city
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    // Both warning conditions hold. They generate only one message.
    assert!(!settle_city_loyalty(&mut s.world_mut(&mut context), city));
    assert_eq!(
        context
            .reports()
            .cities
            .as_slice()
            .iter()
            .filter(|d| matches!(d, c6_sim::state::Report::CityLosingLoyalty { .. }))
            .count(),
        1
    );
    let saved: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let visible = |s: &GameState, actor| {
        PlayerView::new(
            c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
            sim.stock_ids(),
            actor,
        )
        .unwrap()
        .own_city(city)
        .map(|c| c.identity.loyalty_warning)
    };
    assert_eq!(visible(&saved, A), Some(true));
    assert_eq!(visible(&saved, B), None);
    assert!(!settle_city_loyalty(&mut s.world_mut(&mut context), city));
    assert_eq!(visible(&s, A), Some(false));
    let mut acquired = saved;
    acquired.world_mut(&mut context).transfer_city(city, B);
    assert_eq!(visible(&acquired, B), Some(false));
    assert_eq!(visible(&acquired, A), None);
}

#[test]
fn capital_loss_suspends_age_pressure_and_claimants_follow_source_order() {
    let (sim, (city, capital)) = scenario(
        &[PlayerKind::FreeCities, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let city = found(w, A, 10);
            let capital = found(w, B, 21);
            let source = found(w, B, 5);
            w.edit_city(source, |c| c.population = 4);
            w.edit_age(B, |a| a.age = c6_rules::Age::Dark);
            found(w, C, 14);
            w.set_met(A, B);
            w.set_met(A, C);
            (city, capital)
        },
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    settle_city_loyalty(&mut w, city);
    assert_eq!(
        w.state().cities().get(city).unwrap().identity.accumulated,
        [(C, 306), (B, 256)]
    );
    w.remove_city(capital).unwrap();
    settle_city_loyalty(&mut w, city);
    assert_eq!(
        w.state().cities().get(city).unwrap().identity.accumulated,
        [(C, 612), (B, 768)]
    );
}
