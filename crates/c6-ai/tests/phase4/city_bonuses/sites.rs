use super::super::trade::setup;
use super::*;
use c6_core::{Direction, ImprovementKind, Yields};
use c6_core::{DistrictKind, ResourceKind, UnitKind};
use c6_rules::{CityState::*, Feature};
use c6_sim::state::{NalandaReward, ProductionItem};

fn site(minor: CityState) -> ImprovementKind {
    stock_rules()
        .improvements
        .iter()
        .find(|d| d.city_state == Some(minor))
        .unwrap()
        .kind
}
fn civic(w: &mut WorldMut<'_>, key: &str) {
    w.player_mut(A).unwrap().civics.insert(
        stock_rules()
            .civics
            .iter()
            .find(|c| c.key == key)
            .unwrap()
            .kind
            .index(),
    );
}
fn tech(w: &mut WorldMut<'_>, key: &str) {
    w.player_mut(A).unwrap().techs.insert(
        stock_rules()
            .techs
            .iter()
            .find(|t| t.key == key)
            .unwrap()
            .kind
            .index(),
    );
}
fn tile(s: &GameState, p: PlotId) -> Yields {
    economy::plot_yields(stock_rules(), s, p, Some(A))
}
fn build(builder: UnitId, minor: CityState) -> Command {
    Command::Unit(UnitOrder::ImproveTile {
        builder,
        improvement: site(minor),
    })
}
fn complete(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::DistrictKind, p: PlotId) {
    w.claim_plot_for_city(city, p);
    economy::complete_item(w, city, ProductionItem::District { kind, plot: p });
}

#[test]
fn city_state_builds_its_own_improvement_without_a_suzerain() {
    let r = stock_rules();
    scenario(&[Major, Minor], |w| {
        found(w, A, 3);
        w.player_mut(B).unwrap().city_state = Some(RapaNui);
        found(w, B, 12);
        let builder = spawn(w, B, UnitKind::Builder, 13);
        assert_eq!(w.state().suzerain(B), None);
        assert_eq!(
            economy::can_build_improvement(r, w.state(), B, builder, site(RapaNui)),
            Ok(plot(13))
        );
        assert_eq!(
            economy::can_build_improvement(r, w.state(), B, builder, site(Cahokia)),
            Err("city-state improvement is unavailable")
        );
    });
}

#[test]
fn construction_list_and_execution_follow_live_envoys_and_site_restrictions() {
    let r = stock_rules();
    for (minor, hills, adjacent) in [
        (Armagh, true, false),
        (Granada, true, false),
        (Cahokia, false, false),
        (Caguana, false, false),
        (Nalanda, false, false),
        (LaVenta, true, true),
        (Nazca, false, true),
        (RapaNui, true, true),
        (Samarkand, true, false),
    ] {
        let (mut sim, (builder, other)) = scenario(&[Major, Major, Minor], |w| {
            let city = found(w, A, 3);
            found(w, B, 12);
            found(w, C, 18);
            w.claim_plot_for_city(city, plot(6));
            let b = spawn(w, A, UnitKind::Builder, 4);
            let other = spawn(w, A, UnitKind::Builder, 6);
            let terrain = if minor == Nazca {
                Terrain::Desert
            } else {
                Terrain::Plains
            };
            w.set_terrain(plot(6), terrain, false);
            let legal = |w: &WorldMut<'_>| {
                economy::can_build_improvement(r, w.state(), A, b, site(minor)).is_ok()
            };
            w.set_terrain(plot(4), terrain, false);
            assert!(!legal(w));
            effect(w, C, minor);
            assert!(legal(w), "{minor:?}");
            w.set_terrain(plot(4), terrain, true);
            assert_eq!(legal(w), hills, "{minor:?}");
            w.set_terrain(plot(4), terrain, false);
            w.set_resource(plot(4), ResourceKind::Wheat);
            assert!(!legal(w));
            w.set_resource(plot(4), ResourceKind::NONE);
            w.set_improvement(plot(5), site(minor));
            w.set_improvement_pillaged(plot(5), true);
            assert_eq!(legal(w), adjacent);
            w.set_improvement(plot(5), ImprovementKind::NONE);
            (b, other)
        });
        let allowed = |sim: &Simulator, b| {
            PlayerView::from_simulator(sim, A)
                .unwrap()
                .legal_improvements(b)
                .contains(&site(minor))
        };
        assert!(allowed(&sim, builder));
        sim.trace_decision(A, build(builder, minor)).unwrap();
        assert!(allowed(&sim, other));
        let before = tile(sim.state(), plot(4));
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .add_envoys(B, C, 3);
        let mut sim = Simulator::from_snapshot(state);
        assert!(!allowed(&sim, other));
        assert!(sim.trace_decision(A, build(other, minor)).is_err());
        assert_eq!(sim.state().board().improvement(plot(4)), Some(site(minor)));
        assert_eq!(tile(sim.state(), plot(4)), before);
    }
}

#[test]
fn feature_sites_precede_terrain_rows_but_moai_reject_neighboring_woods_and_jungle() {
    let r = stock_rules();
    for (minor, feature) in [
        (LaVenta, Feature::VolcanicSoil),
        (Cahokia, Feature::Floodplains),
        (RapaNui, Feature::VolcanicSoil),
    ] {
        scenario(&[Major, Major, Minor], |w| {
            found(w, A, 3);
            effect(w, C, minor);
            let b = spawn(w, A, UnitKind::Builder, 4);
            let legal = |w: &WorldMut<'_>| {
                economy::can_build_improvement(r, w.state(), A, b, site(minor)).is_ok()
            };
            w.set_terrain(plot(4), Terrain::Snow, false);
            assert!(!legal(w));
            w.set_feature(plot(4), feature);
            assert!(legal(w));
            w.set_resource(plot(4), ResourceKind::Stone);
            assert!(!legal(w));
            w.set_resource(plot(4), ResourceKind::NONE);
            for neighbor in [Feature::Woods, Feature::Rainforest] {
                w.set_feature(plot(5), neighbor);
                assert_eq!(legal(w), minor != RapaNui);
            }
        });
    }
}

#[test]
fn nalanda_draws_one_researchable_technology_even_across_reload_and_new_builds() {
    let r = stock_rules();
    let (mut sim, (first, second)) = scenario(&[Major, Major, Minor], |w| {
        found(w, A, 3);
        found(w, B, 12);
        found(w, C, 18);
        effect(w, C, Nalanda);
        (
            spawn(w, A, UnitKind::Builder, 4),
            spawn(w, A, UnitKind::Builder, 2),
        )
    });
    let before = sim.snapshot();
    let report = sim.trace_decision(A, build(first, Nalanda)).unwrap();
    let techs: Vec<_> = report
        .iter()
        .filter_map(|e| match e {
            c6_sim::Observation::TechCompleted { player, tech } if *player == A => Some(*tech),
            _ => None,
        })
        .collect();
    assert_eq!(techs.len(), 1);
    assert!(c6_sim::progression::can_research_tech(
        r, &before, A, techs[0]
    ));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.nalanda_reward, NalandaReward::Granted);
    assert!(p.has_tech(techs[0]));
    let known = p.techs;
    let save = serde_json::to_vec(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(serde_json::from_slice(&save).unwrap())
        .with_runtime_verification(true);
    sim.trace_decision(A, build(second, Nalanda)).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().techs, known);
}

#[test]
fn nalanda_permanent_attachment_can_pay_after_loss_once_a_pillaged_site_is_repaired() {
    let (mut sim, (first, next)) = scenario(&[Major, Major, Minor], |w| {
        found(w, A, 3);
        found(w, B, 12);
        found(w, C, 18);
        effect(w, C, Nalanda);
        w.set_improvement(plot(4), site(Nalanda));
        w.set_improvement_pillaged(plot(4), true);
        (
            spawn(w, A, UnitKind::Warrior, 5),
            spawn(w, A, UnitKind::Warrior, 1),
        )
    });
    let step = |sim: &mut Simulator, unit, x| {
        sim.trace_decision(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) }),
        )
        .unwrap()
    };
    step(&mut sim, first, 6);
    assert_eq!(
        sim.state().players().get(A).unwrap().nalanda_reward,
        NalandaReward::Attached
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_envoys(B, C, 4);
    w.set_improvement_pillaged(plot(4), false);
    let mut sim = Simulator::from_snapshot(s);
    let events = step(&mut sim, next, 2);
    assert!(
        events
            .iter()
            .any(|e| matches!(e,c6_sim::Observation::TechCompleted{player,..} if *player==A))
    );
    assert_eq!(
        sim.state().players().get(A).unwrap().nalanda_reward,
        NalandaReward::Granted
    );
}
#[test]
fn monastery_and_mounds_count_completed_own_districts_and_apply_city_caps() {
    let r = stock_rules();
    scenario(&[Major, Major], |w| {
        let city = found(w, A, 3);
        let other = found(w, B, 13);
        let [own, foreign] = [Direction::SouthEast, Direction::NorthEast]
            .map(|d| w.state().board().geometry().neighbor(plot(4), d).unwrap());
        complete(w, city, DistrictKind::Campus, own);
        complete(w, other, DistrictKind::TheaterSquare, foreign);
        let housing = |w: &WorldMut<'_>| economy::city_housing(r, w.state(), city);
        let amenities = |w: &WorldMut<'_>| economy::city_net_amenities(r, w.state(), city);
        let base = housing(w);
        let net = amenities(w);
        w.set_improvement(plot(4), site(Armagh));
        assert_eq!(housing(w) - base, 1);
        assert_eq!(tile(w.state(), plot(4)).faith, 300);
        civic(w, "colonialism");
        assert_eq!(housing(w) - base, 2);
        w.set_improvement(plot(4), site(Cahokia));
        assert_eq!(tile(w.state(), plot(4)).food, 200);
        civic(w, "feudalism");
        assert_eq!(tile(w.state(), plot(4)).food, 300);
        tech(w, "replaceable_parts");
        assert_eq!(tile(w.state(), plot(4)).food, 400);
        let id = w.state().board().district(own).unwrap();
        w.edit_district(id, |d| d.pillaged = true);
        assert_eq!(tile(w.state(), plot(4)).food, 300);
        for x in [2, 6] {
            w.claim_plot_for_city(city, plot(x));
            w.set_improvement(plot(x), site(Cahokia));
        }
        assert_eq!(amenities(w) - net, 1);
        assert_eq!(housing(w) - base, 3);
        civic(w, "natural_history");
        assert_eq!(amenities(w) - net, 2);
        civic(w, "cultural_heritage");
        assert_eq!(housing(w) - base, 6);
        for x in [2, 6] {
            w.set_improvement_pillaged(plot(x), true);
        }
        assert_eq!(amenities(w) - net, 1);
        assert_eq!(housing(w) - base, 2);
    });
}

#[test]
fn alcazar_fortifies_and_uses_integer_appeal_monastery_heals_only_on_an_owned_intact_site() {
    let r = stock_rules();
    let (mut sim, (builder, guard, units)) = scenario(&[Major, Major, Minor], |w| {
        let (city, _, _) = setup(w, 12);
        found(w, C, 18);
        effect(w, C, Granada);
        let guard = spawn(w, A, UnitKind::Warrior, 3);
        let worker = spawn(w, A, UnitKind::Builder, 3);
        let units = [1, 5, 11].map(|x| {
            if x == 5 {
                w.claim_plot_for_city(city, plot(x));
            }
            w.set_improvement(plot(x), site(Armagh));
            if x == 5 {
                w.set_improvement_pillaged(plot(x), true);
            }
            let unit = spawn(w, A, UnitKind::Missionary, x);
            w.edit_unit(unit, |u| u.hp = 40);
            unit
        });
        for d in [
            Direction::NorthWest,
            Direction::NorthEast,
            Direction::SouthEast,
        ] {
            let p = w.state().board().geometry().neighbor(plot(3), d).unwrap();
            w.set_feature(p, Feature::Woods);
        }
        (worker, guard, units)
    });
    let before = tile(sim.state(), plot(3));
    sim.trace_decision(A, build(builder, Granada)).unwrap();
    assert_eq!(sim.state().units().get(guard).unwrap().fortified_turns, 2);
    assert_eq!(
        c6_sim::combat::terrain_defense_bonus(r, sim.state(), plot(3)),
        4
    );
    let appeal = c6_sim::progression::parks::appeal(r, sim.state(), plot(3));
    assert!(appeal >= 2);
    assert_eq!(
        tile(sim.state(), plot(3)) - before,
        Yields::whole(0, 0, 0, appeal / 2, 2, 0)
    );
    sim.trace_decision(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    assert_eq!(
        units.map(|id| sim.state().units().get(id).unwrap().hp),
        [55, 40, 40]
    );
}

#[test]
fn nazca_lines_are_unworkable_and_stack_on_owned_neighbors_with_revealed_resources() {
    let r = stock_rules();
    scenario(&[Major, Major], |w| {
        let home = found(w, A, 3);
        let other = found(w, B, 12);
        let p = plot(4);
        let n = w
            .state()
            .board()
            .geometry()
            .neighbor(p, Direction::NorthEast)
            .unwrap();
        w.claim_plot_for_city(home, n);
        for q in [p, n, plot(5)] {
            w.set_terrain(q, Terrain::Desert, false);
        }
        w.set_resource(p, ResourceKind::Wheat);
        w.set_improvement(n, site(Nazca));
        assert_eq!(tile(w.state(), p).faith, 200);
        w.claim_plot_for_city(other, plot(5));
        w.set_improvement(plot(5), site(Nazca));
        assert_eq!(tile(w.state(), p).faith, 200);
        w.claim_plot_for_city(home, plot(5));
        assert_eq!(tile(w.state(), p).faith, 400);
        let base = tile(w.state(), p);
        civic(w, "civil_service");
        tech(w, "mass_production");
        assert_eq!(tile(w.state(), p) - base, Yields::whole(2, 2, 0, 0, 0, 0));
        w.set_terrain(p, Terrain::Desert, true);
        assert_eq!(tile(w.state(), p).production, 100);
        assert_eq!(tile(w.state(), p).food, base.food + 200);
        w.set_improvement_pillaged(n, true);
        assert_eq!(tile(w.state(), p).faith, 200);
        for q in [n, plot(5)] {
            assert!(
                economy::citizens::managed_plots(r, w.state(), A, home)
                    .unwrap()
                    .iter()
                    .all(|job| job.plot != q)
            );
        }
    });
}

#[test]
fn named_district_adjacencies_cross_borders_and_resource_adjacencies_follow_revelation() {
    scenario(&[Major, Major], |w| {
        found(w, A, 3);
        let city = found(w, B, 12);
        let p = plot(4);
        let [campus, holy, entertainment] = [
            Direction::NorthEast,
            Direction::SouthEast,
            Direction::NorthWest,
        ]
        .map(|d| w.state().board().geometry().neighbor(p, d).unwrap());
        complete(w, city, DistrictKind::Campus, campus);
        complete(w, city, DistrictKind::HolySite, holy);
        complete(w, city, DistrictKind::EntertainmentComplex, entertainment);
        w.set_improvement(p, site(Nalanda));
        let base = tile(w.state(), p);
        assert_eq!((base.science, base.faith), (300, 100));
        tech(w, "scientific_theory");
        assert_eq!(tile(w.state(), p).science, 400);
        w.set_improvement(p, site(Caguana));
        w.set_resource(plot(5), ResourceKind::Wheat);
        w.update_player_sight(A, |s, _, _| {
            s.discovered.remove(plot(5).index());
        });
        assert_eq!(tile(w.state(), p).culture, 200);
        w.update_player_sight(A, |s, _, _| {
            s.discovered.insert(plot(5).index());
        });
        assert_eq!(tile(w.state(), p).culture, 300);
        civic(w, "exploration");
        assert_eq!(tile(w.state(), p).culture, 500);
        w.set_resource(plot(5), ResourceKind::Silk);
        w.set_improvement(p, site(Samarkand));
        assert_eq!(tile(w.state(), p).gold, 300);
    });
}
#[test]
fn colossal_heads_round_each_feature_row_and_flight_counts_faith() {
    let r = stock_rules();
    scenario(&[Major, Major], |w| {
        found(w, A, 3);
        let p = plot(4);
        let [forest, jungle, extra] = [Direction::NorthEast, Direction::SouthEast, Direction::East]
            .map(|d| w.state().board().geometry().neighbor(p, d).unwrap());
        w.set_feature(forest, Feature::Woods);
        w.set_feature(jungle, Feature::Rainforest);
        let tourism = |w: &WorldMut<'_>| {
            c6_sim::progression::culture::player_tourism_per_turn(r, w.state(), A)
        };
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::Flight.index());
        let original = tourism(w);
        w.set_improvement(p, site(LaVenta));
        assert_eq!(tile(w.state(), p).faith, 200);
        w.set_feature(extra, Feature::Woods);
        assert_eq!(tile(w.state(), p).faith, 300);
        assert_eq!(tourism(w) - original, 3);
        civic(w, "humanism");
        assert_eq!(tile(w.state(), p).faith, 500);
        assert_eq!(tourism(w) - original, 5);
        w.set_improvement_pillaged(p, true);
        assert_eq!(tourism(w), original);
    });
}

#[test]
fn moai_counts_intact_neighbors_and_applies_coast_and_volcanic_conditions_once() {
    scenario(&[Major, Major], |w| {
        found(w, A, 3);
        let p = plot(4);
        let [sea, lake, other] = [
            Direction::NorthEast,
            Direction::SouthEast,
            Direction::SouthWest,
        ]
        .map(|d| w.state().board().geometry().neighbor(p, d).unwrap());
        w.set_terrain(sea, Terrain::Coast, false);
        w.set_terrain(lake, Terrain::Coast, false);
        w.set_feature(p, Feature::VolcanicSoil);
        w.set_feature(other, Feature::VolcanicSoil);
        for q in [p, other, plot(5)] {
            w.set_improvement(q, site(RapaNui));
        }
        assert_eq!(tile(w.state(), p).culture, 500);
        civic(w, "medieval_faires");
        assert_eq!(tile(w.state(), p).culture, 600);
        w.set_improvement_pillaged(other, true);
        assert_eq!(tile(w.state(), p).culture, 500);
        w.set_feature(p, Feature::None);
        assert_eq!(tile(w.state(), p).culture, 500);
        w.set_feature(other, Feature::None);
        assert_eq!(tile(w.state(), p).culture, 300);
    });
}

#[test]
fn trading_domes_count_in_the_origin_radius_even_if_foreign_or_pillaged_only_while_suzerain() {
    let r = stock_rules();
    scenario(&[Major, Major, Minor], |w| {
        let (city, target, _) = setup(w, 12);
        let domestic = found(w, A, 8);
        found(w, C, 20);
        w.claim_plot_for_city(target, plot(5));
        w.claim_plot_for_city(domestic, plot(6));
        for x in [1, 3, 5, 6] {
            w.set_improvement(plot(x), site(Samarkand));
        }
        w.set_improvement_pillaged(plot(1), true);
        let gold = |w: &WorldMut<'_>, to| economy::trade::route_yields(r, w.state(), city, to).gold;
        let baseline = gold(w, target);
        let internal = gold(w, domestic);
        effect(w, C, Samarkand);
        assert_eq!(gold(w, target) - baseline, 300);
        assert_eq!(gold(w, domestic), internal);
        w.add_envoys(B, C, 3);
        assert_eq!(gold(w, target), baseline);
        assert_eq!(tile(w.state(), plot(3)).gold, 200);
    });
}
