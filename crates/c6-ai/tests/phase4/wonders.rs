use super::*;
use c6_rules::{Channel, TargetKind};
use c6_sim::modifiers::{EvalContext, sum_i32};
use c6_state::ProductionItem;

fn build(w: &mut WorldMut<'_>, city: CityId, key: &str, x: u32) {
    let rules = stock_rules().0;
    let kind = rules.wonders.iter().find(|d| d.key == key).unwrap().kind;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        rules,
        w,
        &rt,
        city,
        ProductionItem::Wonder {
            kind,
            plot: plot(x),
        },
    );
}

#[test]
fn pyramids_grant_one_builder_and_transfer_only_the_recurring_bonus() {
    let (rules, ids) = stock_rules();
    let bonus = |s: &GameState, p| {
        sum_i32(
            rules,
            s,
            TargetKind::Player,
            Channel::BuilderCharges,
            &EvalContext::for_player(p),
        )
    };
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 15);
        build(w, city, "pyramids", 3);
        city
    });
    let mut state = sim.snapshot();
    assert_eq!(bonus(&state, A), 1);
    assert_eq!(bonus(&state, B), 0);
    let unit = state
        .units()
        .iter()
        .find(|(_, u)| u.kind == ids.builder)
        .unwrap()
        .1;
    assert_eq!(unit.charges, rules.unit(ids.builder).charges + 1);
    state.world_mut(&mut DeltaLog::new()).transfer_city(city, B);
    assert_eq!(bonus(&state, A), 0);
    assert_eq!(bonus(&state, B), 1);
    assert_eq!(
        state
            .units()
            .iter()
            .filter(|(_, u)| u.kind == ids.builder)
            .count(),
        1
    );
}

#[test]
fn petra_bonuses_stay_within_host_territory_and_exclude_floodplains() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, A, 9);
        found(w, B, 15);
        for x in [2, 3, 4, 9, 10] {
            w.set_terrain(plot(x), Terrain::Desert, false);
        }
        w.set_feature(plot(4), c6_rules::Feature::Floodplains);
        build(w, city, "petra", 2);
    });
    let y = |x| economy::plot_yields(sim.rules(), sim.state(), plot(x), Some(A));
    // Compare desert centers so the minimum yield cancels before Petra's bonus.
    assert_eq!(y(9), c6_core::Yields::whole(2, 1, 0, 0, 0, 0));
    assert_eq!(y(3) - y(9), c6_core::Yields::whole(2, 1, 2, 0, 0, 0));
    assert_eq!(y(10), c6_core::Yields::ZERO);
    assert_eq!(y(4).gold, y(10).gold);
}

#[test]
fn free_research_preserves_overflow_and_credits_granted_civic_progress() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 15);
        let mut p = w.player_mut(A).unwrap();
        p.set_science_overflow(200);
        p.set_culture_overflow(300);
        p.set_lifetime_culture(123);
        build(w, city, "oxford_university", 2);
        build(w, city, "bolshoi_theatre", 4);
    });
    let p = sim.state().players().get(A).unwrap();
    // The second draw cannot use a civic unlocked by Code of Laws.
    assert_eq!((p.techs.count(), p.civics.count()), (2, 1));
    assert_eq!(
        (p.science_overflow, p.culture_overflow, p.lifetime_culture),
        (
            200,
            300,
            123 + i64::from(stock_rules().0.civic(stock_rules().1.c_code_of_laws).cost * 100)
                + p.civic_progress.iter().map(|&v| i64::from(v)).sum::<i64>()
        )
    );
}
#[test]
fn jebel_barkal_desert_hills_grant_six_iron_once_per_turn_and_faith_to_owned_centers_within_six() {
    let (r, i) = stock_rules();
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "jebel_barkal")
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let near = found(w, A, 9);
        let far = found(w, A, 14);
        let enemy = found(w, B, 6);
        let item = ProductionItem::Wonder {
            kind,
            plot: plot(3),
        };
        w.set_terrain(plot(3), Terrain::Desert, true);
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        w.player_mut(A).unwrap().insert_tech(i.iron_working);
        for (t, hills, legal) in [
            (Terrain::Grassland, true, false),
            (Terrain::Desert, false, false),
            (Terrain::Desert, true, true),
        ] {
            w.set_terrain(plot(3), t, hills);
            assert_eq!(
                economy::can_produce(r, w.state(), city, item).is_ok(),
                legal
            );
        }
        economy::complete_item(r, w, &SimRuntime::rebuild(w.state()), city, item);
        for (owner, c, faith) in [(A, city, 400), (A, near, 400), (A, far, 0), (B, enemy, 0)] {
            assert_eq!(
                c6_sim::modifiers::sum_yields(
                    r,
                    w.state(),
                    TargetKind::City,
                    Channel::YieldFlat,
                    &EvalContext::for_city(owner, c)
                )
                .faith,
                faith
            );
        }
        for stock in [6, 12] {
            economy::collect_strategic_resources(r, w, A);
            economy::collect_strategic_resources(r, w, B);
            assert_eq!(
                w.state().players().get(A).unwrap().strategic_stock[i.iron.index()],
                stock
            );
            assert_eq!(
                w.state().players().get(B).unwrap().strategic_stock[i.iron.index()],
                0
            );
        }
    });
}

fn huey() -> c6_core::WonderKind {
    stock_rules()
        .0
        .wonders
        .iter()
        .find(|d| d.key == "huey_teocalli")
        .unwrap()
        .kind
}

#[test]
fn huey_requires_a_lake_shore_and_counts_the_wonder_plot_and_foreign_lakes_once() {
    use c6_core::EntityId;
    use c6_rules::Feature;
    let (r, _) = stock_rules();
    let kind = huey();
    let item = ProductionItem::Wonder {
        kind,
        plot: plot(4),
    };
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let foreign = found(w, B, 9);
        w.claim_plot_for_city(city, plot(4));
        w.claim_plot_for_city(foreign, plot(5));
        w.player_mut(A)
            .unwrap()
            .insert_tech(r.wonder(kind).prereq_tech.unwrap());
        let valid = |w: &WorldMut<'_>| economy::can_produce(r, w.state(), city, item).is_ok();
        assert!(!valid(w));
        w.set_terrain(plot(4), Terrain::Coast, false);
        assert!(!valid(w));
        w.set_feature(plot(4), Feature::Lake);
        assert!(valid(w));
        for p in w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(4))
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            w.set_terrain(p, Terrain::Coast, false);
            w.set_feature(p, Feature::Lake);
        }
        assert!(!valid(w));
        w.set_feature(plot(3), Feature::None);
        w.set_terrain(plot(3), Terrain::Grassland, false);
        assert!(valid(w));
        city
    });
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let mut s = sim.snapshot();
    let amenities = |s: &GameState| economy::city_net_amenities(r, s, city);
    let old = amenities(&s);
    assert_eq!(
        economy::credit_production(
            r,
            &mut s.world_mut(&mut DeltaLog::new()),
            sim.runtime(),
            city,
            100000
        ),
        Some(item)
    );
    assert_eq!(amenities(&s), old + 6);
    assert_eq!(s.cities().get(city).unwrap().wonder_amenities, 6);
    s.world_mut(&mut DeltaLog::new())
        .set_feature(plot(5), Feature::None);
    let restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(amenities(&restored), old + 6);
}

#[test]
fn huey_lake_yields_move_on_capture_but_the_construction_grant_expires() {
    let (r, i) = stock_rules();
    let (mut sim, (city, u)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        let city = found(w, B, 8);
        for x in [1, 9, 16] {
            w.set_terrain(plot(x), Terrain::Coast, false);
            w.set_feature(plot(x), c6_rules::Feature::Lake);
        }
        w.set_terrain(plot(3), Terrain::Coast, false);
        build(w, city, "huey_teocalli", 9);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, i.warrior, 7))
    });
    let yields = |s: &GameState, x, owner| economy::plot_yields(r, s, plot(x), Some(owner));
    let first = yields(sim.state(), 1, A);
    let second = yields(sim.state(), 16, B);
    let sea = yields(sim.state(), 3, A);
    assert_eq!(sim.state().cities().get(city).unwrap().wonder_amenities, 1);
    attack(&mut sim, u, 8);
    let bonus = c6_core::Yields::whole(1, 1, 0, 0, 0, 0);
    assert_eq!(yields(sim.state(), 1, A), first + bonus);
    assert_eq!(yields(sim.state(), 16, B), second - bonus);
    assert_eq!(yields(sim.state(), 3, A), sea);
    assert_eq!(sim.state().cities().get(city).unwrap().wonder_amenities, 0);
}

fn local_percent(s: &GameState, city: CityId) -> c6_core::Yields {
    c6_sim::modifiers::sum_yields(
        stock_rules().0,
        s,
        TargetKind::City,
        Channel::LocalYieldPercent,
        &EvalContext::for_city(A, city),
    )
}

#[test]
fn amundsen_scott_counts_owned_snow_in_three_rings_for_each_city_including_hills_and_center() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let host = found(w, A, 2);
        let inland = found(w, A, 10);
        let other = found(w, A, 15);
        found(w, B, 21);
        build(w, host, "amundsen_scott_research_station", 3);
        let bonuses = |s: &GameState, id| {
            let y = local_percent(s, id);
            (y.production, y.science)
        };
        assert_eq!(bonuses(w.state(), host), (10, 20));
        for x in [9, 10, 11, 13, 14] {
            w.set_terrain(plot(x), Terrain::Snow, x == 11);
        }
        assert_eq!(bonuses(w.state(), inland), (10, 20));
        // XP2's count starts at one. The fourth owned snow tile, on ring
        // three and assigned to the neighboring city, meets the threshold.
        w.claim_plot_for_city(other, plot(13));
        assert_eq!(bonuses(w.state(), inland), (20, 40));
        assert_eq!(bonuses(w.state(), other), (10, 20));
        w.set_terrain(plot(10), Terrain::Tundra, false);
        assert_eq!(bonuses(w.state(), inland), (10, 20));
    });
}

#[test]
fn casa_requires_established_governors_and_uses_the_home_continent() {
    use c6_rules::GovernorKind as G;
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_continent(plot(2), 1);
        w.set_continent(plot(9), 2);
        let capital = found(w, A, 2);
        let away = found(w, A, 9);
        found(w, B, 17);
        build(w, capital, "casa_de_contratacion", 3);
        assert_eq!(w.state().players().get(A).unwrap().governor_titles, 3);
        let bonuses = |s: &GameState, id| {
            let y = local_percent(s, id);
            (y.production, y.gold, y.faith)
        };
        w.assign_governor(A, G::Victor, away);
        w.assign_governor(A, G::Magnus, capital);
        assert_eq!(bonuses(w.state(), away), (0, 0, 0));
        for _ in 0..5 {
            w.advance_governors(A);
        }
        assert_eq!(bonuses(w.state(), away), (15, 15, 15));
        assert_eq!(bonuses(w.state(), capital), (0, 0, 0));
        w.unassign_governor(A, away);
        assert_eq!(bonuses(w.state(), away), (0, 0, 0));
    });
}

fn unit_kind(key: &str) -> UnitKind {
    stock_rules()
        .0
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

fn religion(w: &mut WorldMut<'_>, founder: PlayerId, holy_city: CityId) -> c6_core::ReligionId {
    let ids = stock_rules().1;
    let id = w.insert_religion(c6_state::Religion {
        id: c6_core::ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: ids.belief_tithe,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    });
    w.edit_city(holy_city, |c| c.add_religion_pressure(id, 500));
    id
}

#[test]
fn guru_heals_self_and_foreign_coreligionists_and_expires_after_the_last_charge() {
    use c6_sim::ReligionOrder;
    let (_, i) = stock_rules();
    let (mut sim, (guru, other, foreign, civilian)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 15);
        let us = religion(w, A, home);
        let them = religion(w, B, away);
        let guru = spawn(w, A, unit_kind("guru"), 6);
        let other = spawn(w, A, i.apostle, 7);
        let foreign = spawn(w, B, i.missionary, 5);
        let civilian = spawn(w, A, i.builder, 6);
        for id in [guru, other, foreign, civilian] {
            w.edit_unit(id, |u| {
                u.hp = if id == guru { 90 } else { 10 };
                u.religion = Some(if id == other { them } else { us });
            });
        }
        (guru, other, foreign, civilian)
    });
    let heal = |unit| Command::Religion(ReligionOrder::ReligiousHeal { unit });
    assert!(sim.validate(A, &heal(other)).is_err());
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_religious_heal(guru)
    );
    sim.execute(A, heal(guru)).unwrap();
    let s = sim.state();
    let u = s.units().get(guru).unwrap();
    assert_eq!(
        (u.hp, u.charges, u.movement),
        (100, 2, MovementPoints::ZERO)
    );
    assert_eq!(
        [foreign, other, civilian].map(|id| s.units().get(id).unwrap().hp),
        [50, 10, 10]
    );
    assert!(sim.validate(A, &heal(guru)).is_err());
    let mut s = sim.snapshot();
    let ready = |w: &mut WorldMut<'_>| {
        w.edit_unit(guru, |u| {
            u.movement = MovementPoints::ONE;
            u.charges = 1;
        })
    };
    ready(&mut s.world_mut(&mut DeltaLog::new()));
    let mut healthy = s.clone();
    healthy
        .world_mut(&mut DeltaLog::new())
        .edit_unit(foreign, |u| u.hp = 100);
    assert!(
        Simulator::from_snapshot(healthy)
            .validate(A, &heal(guru))
            .is_err()
    );
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(A, heal(guru)).unwrap();
    assert!(sim.state().units().get(guru).is_none());
    assert_eq!(sim.state().units().get(foreign).unwrap().hp, 90);
}

#[test]
fn meenakshi_grants_two_guides_with_three_heals_and_discounts_only_gurus() {
    use c6_sim::{modifiers, movement};
    let (r, i) = stock_rules();
    let kind = unit_kind("guru");
    let (mut sim, (home, missionary, rel)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 16);
        let rel = religion(w, A, home);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            home,
            ProductionItem::District {
                kind: i.holy_site,
                plot: plot(2),
            },
        );
        w.add_city_building(home, i.shrine);
        w.add_city_building(home, i.temple);
        assert_eq!(
            economy::faith_purchase_cost_hundredths(r, w.state(), home, kind),
            Ok(24000)
        );
        build(w, home, "meenakshi_temple", 4);
        let guides: Vec<_> = w
            .state()
            .units()
            .iter()
            .filter_map(|(id, u)| (u.kind == kind).then_some(id))
            .collect();
        assert_eq!(guides.len(), 2);
        for (id, x) in guides.into_iter().zip([6, 18]) {
            let u = w.state().units().get(id).unwrap();
            assert_eq!((u.religion, u.charges), (Some(rel), 3));
            assert_eq!(
                u.movement,
                MovementPoints::from_whole(u32::from(r.unit(u.kind).base_movement))
            );
            w.move_unit(id, plot(x));
        }
        let missionary = spawn(w, A, i.missionary, 7);
        w.edit_unit(missionary, |u| u.religion = Some(rel));
        (home, missionary, rel)
    });
    let s = sim.state();
    assert_eq!(
        economy::faith_purchase_cost_hundredths(r, s, home, kind),
        Ok(20000)
    );
    assert_eq!(
        economy::faith_purchase_cost_hundredths(r, s, home, i.missionary),
        Ok(15000)
    );
    let guided = |s: &GameState, id| {
        let u = s.units().get(id).unwrap();
        assert_eq!(u.religion, Some(rel));
        (
            movement::max_movement(r, s, id),
            modifiers::unit_bonus(r, s, u, Channel::TheologicalStrength),
        )
    };
    for (id, u) in s
        .units()
        .iter()
        .filter(|(_, u)| u.kind == kind || u.kind == i.missionary)
    {
        assert_eq!(
            guided(s, id),
            (
                MovementPoints::from_whole(r.unit(u.kind).base_movement as u32 + 1),
                5
            )
        );
    }
    let next = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .spatial_queries()
        .route(missionary, plot(8))
        .unwrap()[0];
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: missionary,
            to: plot(8),
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(missionary).unwrap().movement,
        next.remaining
    );
    assert_eq!(
        guided(sim.state(), missionary),
        (MovementPoints::from_whole(4), 0)
    );
}

#[test]
fn sankore_and_zimbabwe_route_endpoints_count_local_bonus_copies_without_improvements() {
    use c6_sim::economy::trade::{city_trade_route_yields, route_yields};
    let (r, _) = stock_rules();
    let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let (origin, dest, trader) = super::trade::setup(w, 11);
        let local = found(w, A, 16);
        let wheat = r.resources.iter().find(|d| d.key == "wheat").unwrap().kind;
        for x in [1, 3, 5, 6, 10] {
            w.set_resource(plot(x), wheat);
        }
        w.claim_plot_for_city(origin, plot(5));
        w.claim_plot_for_city(origin, plot(6));
        let abroad = route_yields(r, w.state(), origin, dest);
        let domestic = route_yields(r, w.state(), local, dest);
        let host = *w
            .state()
            .cities()
            .get(origin)
            .unwrap()
            .territory
            .iter()
            .find(|&&p| {
                p != plot(2) && p != plot(1) && p != plot(3) && p != plot(5) && p != plot(6)
            })
            .unwrap();
        let z = r
            .wonders
            .iter()
            .find(|d| d.key == "great_zimbabwe")
            .unwrap()
            .kind;
        w.complete_wonder(z, origin, host);
        build(w, dest, "university_sankore", 12);
        let sent = route_yields(r, w.state(), origin, dest);
        assert_eq!(
            (sent.gold - abroad.gold, sent.science - abroad.science),
            (700, 100)
        );
        assert_eq!(
            route_yields(r, w.state(), local, dest).gold - domestic.gold,
            100
        );
        let mut local_state = w.state().clone();
        local_state
            .world_mut(&mut DeltaLog::new())
            .transfer_city(dest, A);
        let d = route_yields(r, &local_state, origin, dest);
        let local_d = route_yields(r, &local_state, local, dest);
        assert_eq!((d.science, d.faith, d.gold - local_d.gold), (200, 100, 600));
        (origin, dest, trader)
    });
    super::trade::send(&mut sim, trader, dest);
    assert_eq!(city_trade_route_yields(r, sim.state(), dest).science, 200);
    assert_eq!(city_trade_route_yields(r, sim.state(), origin).science, 100);
}

#[test]
fn captured_terracotta_grants_permanent_passage_without_repeating_promotions() {
    use c6_sim::movement::prepare_step;
    let (r, i) = stock_rules();
    let k = r.archaeology.unwrap().archaeologist;
    let (mut sim, (worker, theirs, warrior, attacker, city)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            let city = found(w, B, 8);
            let worker = spawn(w, A, k, 14);
            let theirs = spawn(w, B, k, 4);
            let warrior = spawn(w, A, i.warrior, 1);
            let infantry = spawn(w, B, i.warrior, 17);
            let robot = spawn(w, B, unit_kind("giant_death_robot"), 18);
            build(w, city, "terracotta_army", 9);
            assert!(w.state().units().get(infantry).unwrap().can_promote());
            assert!(!w.state().units().get(robot).unwrap().can_promote());
            for p in [A, B] {
                w.player_mut(p).unwrap().insert_civic(i.c_early_empire);
            }
            w.edit_city(city, |c| c.hp = 1);
            (worker, theirs, warrior, spawn(w, A, i.warrior, 7), city)
        });
    assert!(prepare_step(r, sim.state(), sim.runtime(), A, worker, plot(15)).is_err());
    assert!(prepare_step(r, sim.state(), sim.runtime(), B, theirs, plot(3)).is_ok());
    let mut state = sim.snapshot();
    state.world_mut(&mut DeltaLog::new()).set_war(A, B, true);
    sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    attack(&mut sim, attacker, 8);
    assert_eq!(sim.state().cities().get(city).unwrap().owner, A);
    assert!(!sim.state().units().get(warrior).unwrap().can_promote());
    let mut state = sim.snapshot();
    state.world_mut(&mut DeltaLog::new()).set_war(A, B, false);
    let sim = Simulator::from_snapshot(state);
    assert!(prepare_step(r, sim.state(), sim.runtime(), A, worker, plot(15)).is_ok());
    assert!(prepare_step(r, sim.state(), sim.runtime(), B, theirs, plot(3)).is_ok());
}

#[test]
fn captured_pyramids_and_hagia_shift_live_charges_and_retire_exhausted_units() {
    let (_, i) = stock_rules();
    let (mut sim, (builder, missionary, inquisitor, enemy, spent, attacker, city)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            let city = found(w, B, 8);
            let builder = spawn(w, A, i.builder, 2);
            let missionary = spawn(w, A, i.missionary, 3);
            let inquisitor = spawn(w, A, unit_kind("inquisitor"), 4);
            let enemy = spawn(w, B, i.builder, 16);
            let spent = spawn(w, B, i.apostle, 16);
            build(w, city, "pyramids", 9);
            let other = *w
                .state()
                .cities()
                .get(city)
                .unwrap()
                .territory
                .iter()
                .find(|&&p| p != plot(7) && p != plot(8) && p != plot(9))
                .unwrap();
            let k = stock_rules()
                .0
                .wonders
                .iter()
                .find(|d| d.key == "hagia_sophia")
                .unwrap()
                .kind;
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                stock_rules().0,
                w,
                &rt,
                city,
                ProductionItem::Wonder {
                    kind: k,
                    plot: other,
                },
            );
            assert_eq!(
                [enemy, spent].map(|id| w.state().units().get(id).unwrap().charges),
                [4, 4]
            );
            w.edit_unit(spent, |u| u.charges = 1);
            w.set_war(A, B, true);
            w.edit_city(city, |c| c.hp = 1);
            (
                builder,
                missionary,
                inquisitor,
                enemy,
                spent,
                spawn(w, A, i.warrior, 7),
                city,
            )
        });
    attack(&mut sim, attacker, 8);
    assert_eq!(
        [builder, missionary, inquisitor, enemy].map(|id| sim
            .state()
            .units()
            .get(id)
            .unwrap()
            .charges),
        [4, 4, 4, 3]
    );
    assert!(sim.state().units().get(spent).is_none());
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Raze,
        }),
    )
    .unwrap();
    assert_eq!(
        [builder, missionary, inquisitor].map(|id| sim.state().units().get(id).unwrap().charges),
        [3, 3, 3]
    );
}

#[test]
fn golden_gate_modernizes_passable_approaches_and_stacks_resort_and_park_factors() {
    use c6_core::{Direction as D, RouteTier as T};
    use c6_sim::progression::{culture::player_tourism_per_turn, parks::appeal};
    let (r, _) = stock_rules();
    let resort = r
        .improvements
        .iter()
        .find(|d| d.seaside_resort)
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let remote = found(w, A, 12);
        found(w, B, 21);
        let center = plot(4);
        let b = w.state().board();
        let water = b.geometry().neighbor(center, D::SouthWest).unwrap();
        let shore = b.geometry().neighbor(center, D::NorthEast).unwrap();
        w.set_terrain(center, Terrain::Coast, false);
        w.set_terrain(water, Terrain::Coast, false);
        for d in [D::West, D::East, D::NorthEast] {
            w.set_cliff(center, d);
        }
        w.set_route(plot(5), T::Railroad);
        build(w, home, "golden_gate_bridge", 4);
        let b = w.state().board();
        assert_eq!(
            [plot(3), center, plot(5), water, shore].map(|p| b.route_tier(p)),
            [T::Modern, T::Modern, T::Railroad, T::None, T::Modern]
        );
        assert!(!b.crosses_cliff(center, plot(5)) && !b.crosses_cliff(plot(3), center));
        assert!(b.crosses_cliff(center, shore));
        build(w, remote, "cristo_redentor", 13);
        let tourism = |s: &GameState| player_tourism_per_turn(r, s, A);
        let base = tourism(w.state());
        w.set_improvement(plot(2), resort);
        let local = appeal(r, w.state(), plot(2));
        assert!(local >= 4);
        assert_eq!(tourism(w.state()) - base, 4 * local);
        let before = tourism(w.state());
        let plots = [plot(3), plot(2), water, shore];
        let value = plots
            .map(|p| appeal(r, w.state(), p).max(0))
            .iter()
            .sum::<i32>();
        w.create_park(c6_state::works::Park {
            founder: A,
            city: home,
            plots,
        });
        assert_eq!(tourism(w.state()) - before, 2 * value);
    });
}

#[test]
fn oracle_theater_points_and_wonder_building_points_use_the_host_city() {
    use c6_rules::GreatPersonClass as G;
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 16);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            home,
            ProductionItem::District {
                kind: i.theater_square,
                plot: plot(2),
            },
        );
        build(w, home, "oracle", 4);
        w.claim_plot_for_city(home, plot(5));
        w.claim_plot_for_city(home, plot(6));
        build(w, home, "terracotta_army", 5);
        build(w, home, "sydney_opera_house", 6);
        c6_sim::progression::great_people::settle_great_people(r, i, w, A);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(
            [G::Writer, G::Artist, G::Musician, G::General].map(|g| p.gp_earned[g as usize]),
            [300, 100, 600, 100]
        );
    });
}

#[test]
fn great_library_rewards_other_players_scientists_and_broadway_draws_only_atomic_inspirations() {
    use c6_rules::{Era, GreatPersonClass as G};
    use c6_sim::progression::great_people::{Currency, Order, initialize};
    let (r, _) = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let host = found(w, B, 16);
        build(w, host, "great_library", 15);
        let p = w.state().players().get(B).unwrap();
        assert!(
            r.techs
                .iter()
                .filter(|t| t.era <= Era::Classical && t.has_boost)
                .all(|t| p.tech_boosts.contains(t.kind.index()))
        );
        let before = p.civic_boosts.clone();
        build(w, host, "broadway", 17);
        let p = w.state().players().get(B).unwrap();
        let new = p
            .civic_boosts
            .iter_ones()
            .filter(|&k| !before.contains(k))
            .map(|k| r.civics[k].era)
            .collect::<Vec<_>>();
        assert_eq!(new, [Era::Atomic]);
        w.player_mut(A).unwrap().set_gold(1_000_000);
        initialize(r, w);
    });
    let boosts = |sim: &Simulator| {
        sim.state()
            .players()
            .get(B)
            .unwrap()
            .tech_boosts
            .iter_ones()
            .count()
    };
    let before = boosts(&sim);
    let scientist = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .great_people()
        .find(|o| o.person.definition().unwrap().class == G::Scientist)
        .unwrap()
        .person;
    sim.execute(
        A,
        Command::GreatPerson(Order::Patronize(scientist, Currency::Gold)),
    )
    .unwrap();
    assert_eq!(boosts(&sim), before + 1);
}

#[test]
fn great_lighthouse_helps_naval_and_embarked_units_but_not_admirals() {
    use c6_sim::movement::max_movement;
    let (r, i) = stock_rules();
    let (sim, (ship, worker, admiral, embarked)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 16);
        for x in 4..=7 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        build(w, home, "great_lighthouse", 4);
        let worker = spawn(w, A, i.builder, 5);
        w.edit_unit(worker, |u| u.embarked = true);
        (
            spawn(w, A, i.galley, 6),
            worker,
            spawn(w, A, unit_kind("great_admiral"), 7),
            [
                "barbarian_horse_archer",
                "warrior_monk",
                "ranger",
                "battering_ram",
                "military_engineer",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, k)| {
                let x = 8 + i as u32;
                w.set_terrain(plot(x), Terrain::Coast, false);
                let id = spawn(w, A, unit_kind(k), x);
                w.edit_unit(id, |u| u.embarked = true);
                id
            })
            .collect::<Vec<_>>(),
        )
    });
    let movement = |id| max_movement(r, sim.state(), id);
    assert_eq!(
        movement(ship),
        MovementPoints::from_whole(r.unit(i.galley).base_movement as u32 + 1)
    );
    assert_eq!(movement(worker), MovementPoints::from_whole(3));
    for (id, allowance) in embarked.into_iter().zip([2, 2, 3, 2, 3]) {
        assert_eq!(movement(id), MovementPoints::from_whole(allowance));
    }
    assert_eq!(
        movement(admiral),
        MovementPoints::from_whole(r.unit(unit_kind("great_admiral")).base_movement as u32)
    );
}

#[test]
fn wonder_grants_record_each_city_creation_for_progressive_unit_costs() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 16);
        religion(w, A, city);
        let rt = SimRuntime::rebuild(w.state());
        let site = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(3), c6_core::Direction::NorthWest)
            .unwrap();
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            ProductionItem::District {
                kind: i.holy_site,
                plot: site,
            },
        );
        w.add_city_building(city, i.shrine);
        w.add_city_building(city, i.temple);
        build(w, city, "pyramids", 2);
        build(w, city, "meenakshi_temple", 4);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.unit_built_count(i.builder), 1);
        assert_eq!(p.unit_built_count(unit_kind("guru")), 2);
        // Both religious origins are occupied until one guide moves away.
        assert!(
            economy::faith_purchase_cost_hundredths(r, w.state(), city, unit_kind("guru")).is_err()
        );
        let guide = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == unit_kind("guru") && u.plot == site)
            .unwrap()
            .0;
        w.move_unit(guide, plot(7));
        // A Guru now costs 120 + 2*12 production. Double it for Faith,
        // then apply Meenakshi's 30 percent discount and round down by 5.
        assert_eq!(
            economy::faith_purchase_cost_hundredths(r, w.state(), city, unit_kind("guru")),
            Ok(20_000)
        );
    });
}
