use super::*;
use c6_core::Yields;
use c6_core::{CivicKind, DistrictKind, TechKind, UnitKind};
use c6_rules::{Age, Channel, Era, Leader, TargetKind, Unlock, training::Training};
use c6_sim::{modifiers::Evaluation, progression::ages};

fn choose(w: &mut WorldMut<'_>, leader: Leader) {
    w.edit_player_facts(A, |p| {
        p.leader = Some(leader);
    });
    w.edit_player(A, |p| {
        for &u in &stock_rules().leader(Some(leader)).unwrap().unlocks {
            match u {
                Unlock::District(k, _) => {
                    p.unique_districts.insert(k.index());
                }
                Unlock::Unit(k, _) => {
                    p.unique_units.insert(k.index());
                }
                _ => (),
            }
        }
    })
}

fn unit(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

fn delta_with_leader(s: &GameState, leader: Leader, origin: CityId, dest: CityId) -> Yields {
    let r = stock_rules();
    let base = economy::trade::route_yields(r, s, origin, dest);
    let mut copy = s.clone();
    choose(
        &mut copy.world_mut(&mut c6_sim::SimRuntime::setup()),
        leader,
    );
    economy::trade::route_yields(r, &copy, origin, dest) - base
}

#[test]
fn grand_embassy_ceilings_compare_distinct_completions_in_each_tree_for_major_partners() {
    for (minor, lead) in [(false, 0), (false, 1), (false, 3), (false, 4), (true, 4)] {
        let (sim, (origin, dest, _)) = scenario(
            &[
                PlayerKind::Major,
                if minor {
                    PlayerKind::CityState
                } else {
                    PlayerKind::Major
                },
            ],
            |w| {
                let t = setup(w, 8);
                w.edit_player_facts(B, |p| {
                    for k in [
                        TechKind::Mining,
                        TechKind::Pottery,
                        TechKind::Sailing,
                        TechKind::Writing,
                    ]
                    .into_iter()
                    .take(lead)
                    {
                        p.techs.insert(k.index());
                    }
                    for k in [
                        CivicKind::CodeOfLaws,
                        CivicKind::Craftsmanship,
                        CivicKind::ForeignTrade,
                        CivicKind::StateWorkforce,
                    ]
                    .into_iter()
                    .take(4 - lead)
                    {
                        p.civics.insert(k.index());
                    }
                });
                for _ in 0..6 {
                    w.edit_player(B, |p| {
                        p.repeated_techs += 1;
                        p.repeated_civics += 1;
                    });
                }
                t
            },
        );
        let expected = |n: usize| if minor { 0 } else { n.div_ceil(3) as i32 };
        assert_eq!(
            delta_with_leader(sim.state(), Leader::Peter, origin, dest),
            Yields::whole(0, 0, 0, expected(lead), expected(4 - lead), 0)
        );
    }
}

#[test]
fn grand_embassy_live_route_loses_science_when_its_owner_catches_up() {
    let r = stock_rules();
    let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        choose(w, Leader::Peter);
        w.edit_player_facts(B, |facts| facts.techs.insert(TechKind::Mining.index()));
        t
    });
    let before = economy::trade::route_yields(r, sim.state(), origin, dest);
    send(&mut sim, trader, dest);
    assert_eq!(income(&sim, origin), before);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player_facts(A, |facts| facts.techs.insert(TechKind::Mining.index()));
    let after = economy::trade::route_yields(r, &s, origin, dest);
    assert_eq!(before.science - after.science, 100);
}

#[test]
fn sahel_merchants_only_counts_assigned_flat_desert_in_three_rings_on_international_routes() {
    let (sim, ((origin, dest, _), home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 15);
        let home = found(w, A, 7);
        let origin = t.0;
        for x in [1, 2, 3, 4, 5, 6, 15] {
            w.set_terrain(plot(x), Terrain::Desert, x == 3);
        }
        w.claim_plot_for_city(origin, plot(4));
        // x5 is in reach but belongs to another city, x6 is too far.
        w.claim_plot_for_city(home, plot(5));
        w.transfer_territory(origin, plot(6));
        (t, home)
    });
    assert_eq!(
        delta_with_leader(sim.state(), Leader::MansaMusa, origin, dest),
        Yields::whole(0, 0, 3, 0, 0, 0)
    );
    assert_eq!(
        delta_with_leader(sim.state(), Leader::MansaMusa, origin, home),
        Yields::ZERO
    );
}

#[test]
fn capacity_accumulates_on_consecutive_golden_and_heroic_entries_only() {
    scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::MansaMusa);
        found(w, A, 2);
        found(w, B, 18);
        for (era, add, age, capacity) in [
            (Era::Classical, 100, Age::Golden, 1),
            (Era::Medieval, 100, Age::Golden, 2),
            (Era::Renaissance, 0, Age::Dark, 2),
            (Era::Industrial, 100, Age::Heroic, 3),
        ] {
            for owner in [A, B] {
                w.edit_player_facts(owner, |facts| facts.ages.era_score += add);
            }
            ages::advance(w, era);
            ages::advance(w, era);
            let p = w.state().players().get(A).unwrap();
            assert_eq!((p.ages.age, p.trade_capacity), (age, capacity));
            assert_eq!(w.state().players().get(B).unwrap().trade_capacity, 0);
        }
    });
}

#[test]
fn foreign_foundings_use_the_latest_researched_melee_even_without_resources_and_keep_the_continent_after_loss()
 {
    let r = stock_rules();
    let redcoat = unit("english_redcoat");
    let (sim, first) = scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::Victoria);
        w.edit_player_facts(A, |facts| {
            facts
                .techs
                .insert(r.unit(redcoat).prereq_tech.unwrap().index())
        });
        for (x, c) in [(2, 1), (7, 2), (12, 2), (17, 3), (22, 4)] {
            w.set_continent(plot(x), c);
        }
        found(w, A, 2);
        found(w, B, 22);
        let city = found(w, A, 7);
        assert_eq!(w.state().players().get(A).unwrap().trade_capacity, 1);
        city
    });
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(first, B);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    found(&mut w, A, 12);
    assert_eq!(w.state().players().get(A).unwrap().trade_capacity, 1);
    found(&mut w, A, 17);
    let player = w.state().players().get(A).unwrap();
    assert_eq!(player.trade_capacity, 2);
    assert_eq!(player.settled_continents, [1, 2, 3]);
    let soldiers: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter(|(_, u)| u.kind == redcoat)
        .collect();
    assert_eq!(soldiers.len(), 2);
    let (id, u) = soldiers[1];
    assert_eq!(u.plot, plot(17));
    let strength = |s: &GameState| {
        c6_sim::combat::evaluate_unit_strength(
            c6_sim::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            id,
            true,
            AttackMode::Melee,
            None,
            plot(17),
            plot(18),
        )
    };
    let foreign = strength(w.state());
    w.set_continent(plot(17), 1);
    assert_eq!(foreign - strength(w.state()), 10);
}

#[test]
fn acquiring_a_foreign_city_marks_the_continent_without_granting_settlement_rewards() {
    scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::Victoria);
        for (x, c) in [(2, 1), (7, 2), (12, 2), (17, 3)] {
            w.set_continent(plot(x), c);
        }
        found(w, A, 2);
        found(w, B, 17);
        let city = found(w, B, 7);
        w.transfer_city(city, A);
        w.transfer_city(city, B);
        found(w, A, 12);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.settled_continents, [1, 2]);
        assert!(p.units.is_empty());
        assert_eq!(p.trade_capacity, 0);
    });
}

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
fn every_completed_dockyard_gives_victoria_the_strongest_ship_but_repairs_do_not() {
    let r = stock_rules();
    let dock = r
        .leader(Some(Leader::Victoria))
        .unwrap()
        .district(DistrictKind::Harbor);
    let ship = unit("english_seadog");
    scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::Victoria);
        found(w, B, 20);
        for x in [3, 10] {
            let city = found(w, A, x);
            let site = plot(x + 1);
            w.set_terrain(site, Terrain::Coast, false);
            w.edit_player_facts(A, |p| {
                p.techs.insert(TechKind::Sailing.index());
                p.techs.insert(TechKind::Shipbuilding.index());
                if x == 10 {
                    p.civics.insert(CivicKind::Mercantilism.index());
                }
            });
            complete(
                w,
                city,
                ProductionItem::District {
                    kind: dock,
                    plot: site,
                },
            );
            let (id, u) = w
                .state()
                .units()
                .iter()
                .find(|(_, u)| u.plot == site)
                .unwrap();
            // XP2 ranks by strongest weapon. Galley (30) beats Quadrireme (25).
            let expected = if x == 10 { ship } else { unit("galley") };
            assert_eq!(u.kind, expected);
            let base = u32::from(r.unit(expected).base_movement);
            assert_eq!(u.movement, MovementPoints::from_whole(base));
            assert_eq!(u.movement_start, u.movement);
            assert_eq!(
                c6_sim::movement::max_movement(r, w.state(), id),
                MovementPoints::from_whole(base + 1)
            );
            let district = w.state().board().district(site).unwrap();
            w.edit_district(district, |d| d.pillaged = true);
            assert!(w.state().unit_grants(id).training.has(Training::Dockyard));
            complete(w, city, ProductionItem::RepairDistrict(district));
        }
        assert_eq!(w.state().players().get(A).unwrap().units.len(), 2);
    });
}

#[test]
fn eleanor_gets_dockyard_training_and_foreign_base_yields_without_victoria_grants() {
    let r = stock_rules();
    let dock = r
        .leader(Some(Leader::EleanorEngland))
        .unwrap()
        .district(DistrictKind::Harbor);
    scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::EleanorEngland);
        w.set_continent(plot(2), 1);
        w.set_continent(plot(8), 2);
        found(w, A, 2);
        found(w, B, 20);
        let city = found(w, A, 8);
        let site = plot(9);
        w.set_terrain(site, Terrain::Coast, false);
        complete(
            w,
            city,
            ProductionItem::District {
                kind: dock,
                plot: site,
            },
        );
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.trade_capacity, 0);
        assert!(p.units.is_empty());
        let yields = |s: &GameState| {
            let mut ctx = Evaluation::for_city(r, s, A, city);
            ctx.plot = Some(site);
            let loyalty = ctx.sum_i32(TargetKind::City, Channel::LoyaltyPerTurn);
            let gold = ctx
                .sum_yields(TargetKind::City, Channel::DistrictYieldFlat)
                .gold;
            (loyalty, gold)
        };
        assert_eq!(yields(w.state()), (4, 200));
        w.set_continent(plot(8), 1);
        assert_eq!(yields(w.state()), (0, 0));
        w.set_continent(plot(8), 2);
        complete(w, city, ProductionItem::Unit(UnitKind::Galley));
        let trained = w.state().players().get(A).unwrap().units[0];
        let district = w.state().board().district(site).unwrap();
        w.edit_district(district, |d| d.pillaged = true);
        assert_eq!(yields(w.state()), (0, 0));
        complete(w, city, ProductionItem::Unit(UnitKind::Galley));
        let ordinary = w.state().players().get(A).unwrap().units[1];
        assert!(
            w.state()
                .unit_grants(trained)
                .training
                .has(Training::Dockyard)
        );
        assert!(
            !w.state()
                .unit_grants(ordinary)
                .training
                .has(Training::Dockyard)
        );
    });
}

#[test]
fn ortoo_counts_post_owners_once_and_follows_city_transfers() {
    let (mut sim, (dest, trader)) = scenario(&[PlayerKind::Major; 3], |w| {
        choose(w, Leader::GenghisKhan);
        let (_, dest, trader) = setup(w, 8);
        found(w, B, 13);
        found(w, C, 20);
        w.set_met(A, C);
        (dest, trader)
    });
    send(&mut sim, trader, dest);
    let mut s = sim.snapshot();
    let scores = |s: &GameState| {
        [B, C]
            .map(|target| c6_sim::diplomacy::intelligence::visibility(stock_rules(), s, A, target))
    };
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    economy::trade::cancel_routes_between(&mut w, A, B);
    assert_eq!(scores(w.state()), [1, 0]);
    // Transfer creates a fresh trade component. A new post must be
    // established before the recipient contributes visibility.
    w.transfer_city(dest, C);
    assert_eq!(scores(w.state()), [0, 0]);
    w.edit_city(dest, |city| {
        city.trading_posts.insert(A.index());
    });
    assert_eq!(scores(w.state()), [0, 1]);
    let second = found(&mut w, C, 16);
    w.edit_city(second, |city| {
        city.trading_posts.insert(A.index());
    });
    assert_eq!(scores(w.state()), [0, 1]);
    w.transfer_city(dest, B);
    let saved = serde_json::to_vec(w.state()).unwrap();
    assert_eq!(scores(&serde_json::from_slice(&saved).unwrap()), [0, 1]);
}
