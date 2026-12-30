use super::*;
use c6_core::{BuildingKind, ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_core::{DistrictKind, ReligionId, RouteTier, WonderKind};
use c6_rules::Feature;
use c6_sim::CityOrder;
use c6_sim::movement::infrastructure;
use c6_sim::state::ProductionItem::{self, District, Wonder};

fn kind(key: &str) -> WonderKind {
    stock_rules()
        .wonders
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn district(key: &str) -> DistrictKind {
    stock_rules()
        .districts
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn unlock(w: &mut WorldMut<'_>, owner: PlayerId, kind: WonderKind) {
    let d = stock_rules().wonder(kind);
    w.edit_player_facts(owner, |p| {
        if let Some(t) = d.prereq_tech {
            p.techs.insert(t.index());
        }
        if let Some(c) = d.prereq_civic {
            p.civics.insert(c.index());
        }
    })
}
fn site(kind: WonderKind, x: u32) -> ProductionItem {
    Wonder {
        kind,
        plot: plot(x),
    }
}
fn legal(s: &GameState, city: CityId, kind: WonderKind, x: u32) -> bool {
    economy::can_produce(stock_rules(), s, city, site(kind, x)).is_ok()
}
fn build(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}
fn set(sim: &mut Simulator, city: CityId, item: ProductionItem) {
    let actor = sim.state().active_player();
    sim.execute(
        actor,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
}
fn credit(sim: &Simulator, city: CityId, gain: i32) -> GameState {
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    economy::credit_production(&mut w, city, gain);
    c6_sim::visibility::refresh_all(&mut w);
    state
}

#[test]
fn first_in_queue_clears_and_reserves_the_site_and_a_suspended_wonder_keeps_it() {
    let rules = stock_rules();
    let k = kind("hanging_gardens");
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 9);
        found(w, B, 17);
        unlock(w, A, k);
        for x in [1, 3, 10] {
            w.set_river(plot(x), c6_core::Direction::East);
        }
        w.set_feature(plot(3), Feature::Woods);
        w.set_resource(plot(3), ResourceKind::Wheat);
        assert!(!legal(w.state(), city, k, 3));
        w.edit_player_facts(A, |p| {
            p.techs.insert(TechKind::Mining.index());
            p.techs.insert(
                rules
                    .resource(ResourceKind::Wheat)
                    .harvest
                    .unwrap()
                    .tech
                    .index(),
            );
            p.techs.insert(TechKind::Writing.index());
        });
        (city, other)
    });
    let item = site(k, 3);
    set(&mut sim, city, ProductionItem::Unit(UnitKind::Scout));
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item,
        }),
    )
    .unwrap();
    assert!(sim.state().board().district(plot(3)).is_none());
    assert_eq!(sim.state().board().feature(plot(3)), Feature::Woods);
    assert_eq!(sim.state().board().route(plot(3)), RouteTier::None);
    assert!(
        sim.validate(
            A,
            &Command::City(CityOrder::Produce {
                append: true,
                city,
                item: site(k, 1)
            })
        )
        .is_err()
    );
    sim.execute(
        A,
        Command::City(CityOrder::MoveProduction {
            city,
            from: 1,
            to: 0,
        }),
    )
    .unwrap();
    let s = sim.state();
    let b = s.board();
    assert_eq!(b.wonder_site(plot(3)).unwrap().kind, k);
    assert_eq!(b.route(plot(3)), RouteTier::Ancient);
    assert!(b.district(plot(3)).is_none());
    // This campus would count the city center and a second district if
    // the reserved wonder leaked into district adjacency.
    let neighbors = |x| b.geometry().neighbors_raw(plot(x));
    let campus = neighbors(2)
        .into_iter()
        .find(|n| neighbors(3).contains(n))
        .unwrap();
    assert_eq!(
        economy::district_adjacency_yields(rules, s, DistrictKind::Campus, campus).science,
        0
    );
    assert!(b.resource(plot(3)).is_none());
    assert_eq!(b.feature(plot(3)), Feature::None);
    assert!(s.wonder_city(k).is_none() && b.wonder(plot(3)).is_none());
    assert!(
        !s.cities()
            .get(city)
            .unwrap()
            .worked_plots
            .contains(&plot(3))
    );
    assert!(!legal(s, other, k, 10));
    assert!(!legal(s, city, k, 1));
    assert!(
        economy::can_produce(
            rules,
            s,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(3)
            }
        )
        .is_err()
    );
    let mut sim = Simulator::from_snapshot(credit(&sim, city, 1234));
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    let binary = bincode::serialize(sim.state()).unwrap();
    let restored: GameState = bincode::deserialize(&binary).unwrap();
    assert_eq!(&restored, sim.state());
    let saved = serde_json::to_vec(&restored).unwrap();
    let mut sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
    assert!(!legal(sim.state(), other, k, 10));
    set(&mut sim, city, item);
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].progress,
        1234
    );
    let s = credit(&sim, city, 18000 - 1234);
    assert_eq!(s.wonder_city(k), Some(city));
    assert!(s.board().wonder_site(plot(3)).is_none());
    assert!(s.board().district(plot(3)).is_none());
    assert_eq!(s.board().wonder(plot(3)), Some(k));
}

#[test]
fn losing_an_active_or_suspended_wonder_salvages_half_of_whole_progress_once() {
    let k = kind("oracle");
    for suspended in [false, true] {
        let (mut sim, (city, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            let rival = found(w, B, 17);
            for p in [A, B] {
                unlock(w, p, k);
            }
            for x in [3, 18] {
                w.set_terrain(plot(x), Terrain::Grassland, true);
            }
            (city, rival)
        });
        set(&mut sim, city, site(k, 3));
        let mut sim = Simulator::from_snapshot(credit(&sim, city, 1199));
        let scout = ProductionItem::Unit(UnitKind::Scout);
        if suspended {
            set(&mut sim, city, scout);
        } else {
            sim.execute(
                A,
                Command::City(CityOrder::Produce {
                    append: true,
                    city,
                    item: scout,
                }),
            )
            .unwrap();
        }
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(B);
        let mut sim = Simulator::from_snapshot(s);
        set(&mut sim, rival, site(k, 18));
        let mut state = credit(&sim, rival, 29000);
        assert_eq!(state.wonder_city(k), Some(rival));
        assert_eq!(state.board().wonder_site(plot(3)), None);
        assert_eq!(state.board().route(plot(3)), RouteTier::Ancient);
        assert!(state.cities().get(city).unwrap().suspended.is_empty());
        let c = state.cities().get(city).unwrap();
        assert_eq!(c.production_salvage, 550);
        assert_eq!(c.production_overflow, 0);
        assert_eq!(c.queue.len(), 1);
        assert_eq!(c.queue[0].item, scout);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(A);
        economy::credit_production(&mut w, city, 1);
        assert_eq!(w.state().cities().get(city).unwrap().queue[0].progress, 1);
        let production = economy::city_yields(sim.rules(), w.state(), city).production;
        economy::settle_city_activation(&mut w, city);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.production_salvage, 0);
        assert_eq!(c.queue[0].progress, 551 + production);
    }
}

#[test]
fn bridge_requires_two_shallow_water_runs_and_opposing_passable_land() {
    let k = kind("golden_gate_bridge");
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        w.set_terrain(plot(3), Terrain::Coast, false);
        let ring = w.state().board().geometry().neighbors_raw(plot(3));
        for mask in 0..64u8 {
            if mask & (1 << 4) != 0 {
                continue;
            }
            for (i, &p) in ring.iter().enumerate() {
                w.set_terrain(
                    p,
                    if mask & (1 << i) == 0 {
                        Terrain::Grassland
                    } else {
                        Terrain::Coast
                    },
                    false,
                );
            }
            let starts = (0..6)
                .filter(|i| mask & (1 << i) != 0 && mask & (1 << ((i + 5) % 6)) == 0)
                .count();
            let across = (0..3).any(|i| mask & (9 << i) == 0);
            assert_eq!(
                legal(w.state(), city, k, 3),
                starts == 2 && across,
                "{mask:06b}"
            );
        }
        for (i, &p) in ring.iter().enumerate() {
            w.set_terrain(
                p,
                if i % 3 == 1 {
                    Terrain::Grassland
                } else {
                    Terrain::Coast
                },
                false,
            );
        }
        assert!(legal(w.state(), city, k, 3));
        w.set_terrain(plot(4), Terrain::Mountain, false);
        assert!(!legal(w.state(), city, k, 3));
        w.set_terrain(plot(4), Terrain::Grassland, false);
        w.set_feature(plot(3), Feature::Lake);
        assert!(!legal(w.state(), city, k, 3));
    });
}

#[test]
fn panama_completes_both_connections_but_a_loser_removes_only_local_sites() {
    let k = kind("panama_canal");
    let canal = district("canal");
    let (mut sim, (home, neighbor, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let neighbor = found(w, A, 8);
        let rival = found(w, B, 16);
        for p in [A, B] {
            unlock(w, p, k);
        }
        for (x, c) in [(4, home), (5, home), (6, neighbor), (18, rival)] {
            w.claim_plot_for_city(c, plot(x));
        }
        for x in [3, 7, 19] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        assert!(legal(w.state(), home, k, 5));
        assert!(legal(w.state(), rival, k, 17));
        w.set_terrain(plot(6), Terrain::Grassland, true);
        assert!(!legal(w.state(), home, k, 5));
        w.set_terrain(plot(6), Terrain::Grassland, false);
        w.set_resource(plot(6), ResourceKind::Wheat);
        assert!(!legal(w.state(), home, k, 5));
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                stock_rules()
                    .resource(ResourceKind::Wheat)
                    .harvest
                    .unwrap()
                    .tech
                    .index(),
            )
        });
        (home, neighbor, rival)
    });
    set(&mut sim, home, site(k, 5));
    let s = sim.state();
    assert_eq!(s.board().resource(plot(6)), None);
    for (x, city) in [(4, home), (6, neighbor)] {
        let d = s
            .districts()
            .get(s.board().district(plot(x)).unwrap())
            .unwrap();
        assert_eq!((d.city, d.kind, d.completed), (city, canal, false));
        assert!(
            economy::can_produce(
                sim.rules(),
                s,
                city,
                District {
                    kind: canal,
                    plot: plot(x)
                }
            )
            .is_err()
        );
    }
    for x in 4..=6 {
        assert!(!infrastructure::canal(sim.rules(), s, plot(x)));
    }
    let won = credit(&sim, home, 92000);
    for x in 4..=6 {
        assert!(infrastructure::canal(sim.rules(), &won, plot(x)));
    }
    let mut state = credit(&sim, home, 4100);
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(B);
    let mut other = Simulator::from_snapshot(state);
    set(&mut other, rival, site(k, 17));
    let lost = credit(&other, rival, 92000);
    assert_eq!(lost.cities().get(home).unwrap().production_salvage, 2050);
    assert_eq!(lost.cities().get(neighbor).unwrap().production_salvage, 0);
    for x in 4..=5 {
        assert!(lost.board().district(plot(x)).is_none());
    }
    let far = lost
        .districts()
        .get(lost.board().district(plot(6)).unwrap())
        .unwrap();
    assert_eq!((far.city, far.completed), (neighbor, false));
    assert!(lost.cities().get(home).unwrap().zoning.is_empty());
    for x in [17, 18] {
        assert!(infrastructure::canal(sim.rules(), &lost, plot(x)));
    }
}

#[test]
fn an_ordinary_canal_site_does_not_qualify_for_panama() {
    let k = kind("panama_canal");
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        w.set_terrain(plot(4), Terrain::Coast, false);
        assert!(!legal(w.state(), home, k, 3));
        assert!(
            economy::can_produce(
                stock_rules(),
                w.state(),
                home,
                District {
                    kind: district("canal"),
                    plot: plot(3)
                }
            )
            .is_ok()
        );
    });
}

#[test]
fn one_unpillaged_prerequisite_suffices_and_replacement_must_belong_to_host_city() {
    let k = kind("terracotta_army");
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 6);
        found(w, B, 17);
        unlock(w, A, k);
        w.claim_plot_for_city(other, plot(4));
        w.add_city_building(city, BuildingKind::Barracks);
        build(
            w,
            other,
            District {
                kind: DistrictKind::Encampment,
                plot: plot(4),
            },
        );
        assert!(!legal(w.state(), city, k, 3));
        let n = w.state().board().geometry().neighbors_raw(plot(3))[0];
        w.claim_plot_for_city(city, n);
        build(
            w,
            city,
            District {
                kind: district("ikanda"),
                plot: n,
            },
        );
        assert!(legal(w.state(), city, k, 3));
        w.pillage_building(city, BuildingKind::Barracks);
        assert!(!legal(w.state(), city, k, 3));
        w.add_city_building(
            city,
            rules
                .buildings
                .iter()
                .find(|b| b.key == "stable")
                .unwrap()
                .kind,
        );
        assert!(legal(w.state(), city, k, 3));
    });
}

#[test]
fn temple_requires_a_founded_religion_and_keeps_required_woods() {
    let k = kind("mahabodhi_temple");
    let rules = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        let n = w.state().board().geometry().neighbors_raw(plot(3))[5];
        build(
            w,
            city,
            District {
                kind: DistrictKind::HolySite,
                plot: n,
            },
        );
        w.add_city_building(
            city,
            rules
                .buildings
                .iter()
                .find(|b| b.key == "temple")
                .unwrap()
                .kind,
        );
        w.set_feature(plot(3), Feature::Woods);
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Mining.index()));
        assert!(!legal(w.state(), city, k, 3));
        w.edit_player_facts(A, |facts| facts.religion = Some(ReligionId::new(0)));
        assert!(legal(w.state(), city, k, 3));
        w.set_feature(plot(3), Feature::Rainforest);
        assert!(!legal(w.state(), city, k, 3));
        w.set_feature(plot(3), Feature::Woods);
        city
    });
    set(&mut sim, city, site(k, 3));
    assert_eq!(sim.state().board().feature(plot(3)), Feature::Woods);
}

#[test]
fn neighboring_camp_must_be_owned_unpillaged_and_free_of_enemy_combat_units() {
    let k = kind("temple_artemis");
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        w.set_improvement(plot(4), ImprovementKind::Camp);
        assert!(!legal(w.state(), city, k, 3));
        w.claim_plot_for_city(city, plot(4));
        assert!(legal(w.state(), city, k, 3));
        w.set_improvement_pillaged(plot(4), true);
        assert!(!legal(w.state(), city, k, 3));
        w.set_improvement_pillaged(plot(4), false);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Builder, 4);
        assert!(legal(w.state(), city, k, 3));
        spawn(w, B, UnitKind::Warrior, 4);
        assert!(!legal(w.state(), city, k, 3));
    });
}

#[test]
fn an_unstarted_losing_order_is_removed_without_claiming_the_plot_or_salvage() {
    let k = kind("oracle");
    let (mut sim, (home, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let rival = found(w, B, 17);
        for p in [A, B] {
            unlock(w, p, k);
        }
        for x in [3, 18] {
            w.set_terrain(plot(x), Terrain::Grassland, true);
        }
        (home, rival)
    });
    set(&mut sim, home, ProductionItem::Unit(UnitKind::Scout));
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city: home,
            item: site(k, 3),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    build(&mut w, rival, site(k, 18));
    let c = w.state().cities().get(home).unwrap();
    assert_eq!(c.queue.len(), 1);
    assert_eq!(c.production_salvage, 0);
    assert!(w.state().board().district(plot(3)).is_none());
}

#[test]
fn apadana_requires_capital_adjacency_and_pays_current_owner_for_local_completions() {
    let k = kind("apadana");
    assert_eq!(k.index(), 44);
    let (mut sim, (capital, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let other = found(w, A, 10);
        found(w, B, 18);
        w.claim_plot_for_city(home, plot(5));
        assert!(!legal(w.state(), home, k, 4));
        unlock(w, A, k);
        assert!(legal(w.state(), home, k, 4));
        assert!(!legal(w.state(), home, k, 5));
        assert!(!legal(w.state(), other, k, 11));
        (home, other)
    });
    set(&mut sim, capital, site(k, 4));
    let envoys = |state: &GameState, owner| state.players().get(owner).unwrap().envoys_available;
    let a = envoys(sim.state(), A);
    let b = envoys(sim.state(), B);
    let mut state = credit(&sim, capital, 400 * 100);
    assert_eq!(state.wonder_city(k), Some(capital));
    assert_eq!(envoys(&state, A), a + 2);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    build(&mut w, other, site(kind("petra"), 11));
    assert_eq!(envoys(w.state(), A), a + 2);
    build(&mut w, capital, site(kind("great_library"), 2));
    assert_eq!(envoys(w.state(), A), a + 4);
    w.transfer_city(capital, B);
    assert_eq!(envoys(w.state(), B), b);
    build(&mut w, capital, site(kind("hermitage"), 5));
    assert_eq!(envoys(w.state(), A), a + 4);
    assert_eq!(envoys(w.state(), B), b + 2);
}

#[test]
fn clockwise_wonder_sites_collapse_to_the_reserved_plot_even_when_suspended() {
    let k = kind("oracle");
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        for x in [1, 3, 4] {
            w.claim_plot_for_city(city, plot(x));
            w.set_terrain(plot(x), Terrain::Grassland, true);
        }
        city
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.own_city(city)
            .into_iter()
            .flat_map(|c| c6_sim::economy::wonder_plots(
                sim.rules(),
                sim.state(),
                c,
                view.player(),
                k
            ))
            .eq([plot(3), plot(1), plot(4)])
    );
    let other = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        other
            .own_city(city)
            .into_iter()
            .flat_map(|c| c6_sim::economy::wonder_plots(
                sim.rules(),
                sim.state(),
                c,
                other.player(),
                k
            ))
            .next()
            .is_none()
    );
    set(&mut sim, city, site(k, 1));
    set(&mut sim, city, ProductionItem::Unit(UnitKind::Scout));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_city(city)
            .into_iter()
            .flat_map(|c| c6_sim::economy::wonder_plots(
                sim.rules(),
                sim.state(),
                c,
                PlayerView::from_simulator(&sim, A).unwrap().player(),
                k
            ))
            .eq([plot(1)])
    );
}

#[test]
fn required_district_must_operate_for_placement_but_site_itself_controls_resumption() {
    let k = kind("terracotta_army");
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        w.claim_plot_for_city(city, plot(4));
        build(
            w,
            city,
            District {
                kind: DistrictKind::Encampment,
                plot: plot(4),
            },
        );
        w.add_city_building(city, BuildingKind::Barracks);
        let d = w.state().board().district(plot(4)).unwrap();
        assert!(legal(w.state(), city, k, 3));
        w.edit_district(d, |d| d.pillaged = true);
        assert!(!legal(w.state(), city, k, 3));
        w.edit_district(d, |d| d.pillaged = false);
        w.set_fallout(plot(4), 2);
        assert!(!legal(w.state(), city, k, 3));
        w.set_fallout(plot(4), 0);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Builder, 4);
        assert!(legal(w.state(), city, k, 3));
        spawn(w, B, UnitKind::Warrior, 4);
        assert!(!legal(w.state(), city, k, 3));
        w.set_war(A, B, false);
        assert!(legal(w.state(), city, k, 3));
        city
    });
    set(&mut sim, city, site(k, 3));
    let mut state = credit(&sim, city, 1234);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_war(A, B, true);
    w.set_fallout(plot(4), 2);
    assert!(legal(w.state(), city, k, 3));
    w.set_fallout(plot(3), 2);
    assert!(!legal(w.state(), city, k, 3));
    w.set_fallout(plot(3), 0);
    spawn(&mut w, B, UnitKind::Warrior, 3);
    assert!(!legal(w.state(), city, k, 3));
}

#[test]
fn coastal_wonders_require_access_to_passable_nonlake_water() {
    let k = kind("kilwa_kisiwani");
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        assert!(!legal(w.state(), city, k, 3));
        w.set_terrain(plot(4), Terrain::Coast, false);
        for (feature, ok) in [
            (Feature::Lake, false),
            (Feature::Ice, false),
            (Feature::None, true),
        ] {
            w.set_feature(plot(4), feature);
            assert_eq!(legal(w.state(), city, k, 3), ok);
        }
        w.set_terrain(plot(4), Terrain::Ocean, false);
        assert!(legal(w.state(), city, k, 3));
        w.set_terrain(plot(3), Terrain::Grassland, true);
        assert!(!legal(w.state(), city, k, 3));
    });
}

#[path = "wonder_sites/frontier.rs"]
mod frontier;

#[path = "wonder_sites/duel.rs"]
mod duel;

#[test]
fn wonder_district_protects_an_existing_railroad_from_activation_onward() {
    let k = kind("oracle");
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, k);
        w.set_terrain(plot(3), Terrain::Grassland, true);
        w.set_route(plot(3), RouteTier::Railroad);
        w.set_met(A, B);
        w.set_war(A, B, true);
        city
    });
    set(&mut sim, city, site(k, 3));
    for mut state in [sim.snapshot(), credit(&sim, city, 29000)] {
        assert_eq!(state.board().route(plot(3)), RouteTier::Railroad);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let unit = spawn(&mut w, B, UnitKind::Warrior, 3);
        w.set_active_player(B);
        let mut other = Simulator::from_snapshot(state);
        assert!(!c6_sim::economy::routes::pillage(other.rules(), other.state(), B, unit).is_ok());
        assert!(
            other
                .execute(B, Command::Combat(CombatOrder::PillageRoute { unit }))
                .is_err()
        );
    }
}

#[test]
fn artemis_district_samples_rationalism_before_clearing_rainforest() {
    let r = stock_rules();
    let artemis = kind("temple_artemis");
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "rationalism")
        .unwrap()
        .kind;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 4);
        found(w, B, 17);
        unlock(w, A, artemis);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(TechKind::BronzeWorking.index())
        });
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Writing.index()));
        w.claim_plot_for_city(city, plot(6));
        w.claim_plot_for_city(city, plot(7));
        w.set_improvement(plot(7), ImprovementKind::Camp);
        w.set_terrain(plot(6), Terrain::Plains, false);
        w.set_feature(plot(6), Feature::Rainforest);
        let ring = w.state().board().geometry().neighbors_raw(plot(5));
        let mut rest = ring.into_iter().filter(|&p| p != plot(4) && p != plot(6));
        let second = rest.next().unwrap();
        w.set_terrain(second, Terrain::Plains, false);
        w.set_feature(second, Feature::Rainforest);
        for p in rest {
            w.set_terrain(p, Terrain::Mountain, false);
        }
        build(
            w,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(5),
            },
        );
        w.add_city_building(city, BuildingKind::Library);
        w.edit_player(A, |player| player.active_policies_mut().push(card));
        city
    });
    let science = |s: &GameState| {
        economy::district_adjacency_yields(r, s, DistrictKind::Campus, plot(5)).science
    };
    assert_eq!(science(sim.state()), 400);
    set(&mut sim, city, site(artemis, 6));
    let s = sim.state();
    assert_eq!(s.board().feature(plot(6)), Feature::None);
    assert_eq!(science(s), 300);
    assert_eq!(
        s.players().get(A).unwrap().policy_adjacency(city, card),
        Some(4)
    );
    assert_eq!(
        economy::building_output(r, s, city, BuildingKind::Library)
            .unwrap()
            .science,
        300
    );
}
