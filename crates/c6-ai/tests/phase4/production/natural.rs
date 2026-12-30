use super::*;
use c6_core::{Direction, NaturalWonderKind, Yields};
use c6_core::{DistrictKind, UnitKind};
use c6_rules::{Era, Feature, GreatPersonClass};
use c6_sim::{
    combat, movement,
    progression::{great_people, parks},
};

fn kind(name: &str) -> NaturalWonderKind {
    NaturalWonderKind::new(
        stock_rules()
            .natural_wonders
            .iter()
            .position(|w| w.name == name)
            .unwrap() as u16,
    )
}

#[test]
fn land_and_sea_steps_and_tile_yields_use_the_feature_across_a_footprint() {
    let r = stock_rules();
    for (name, water, passable, cost, defense, yields) in [
        (
            "Great Barrier Reef",
            true,
            true,
            1,
            0,
            Yields::whole(3, 0, 0, 2, 0, 0),
        ),
        (
            "Hạ Long Bay",
            true,
            true,
            1,
            15,
            Yields::whole(3, 1, 0, 0, 1, 0),
        ),
        ("Galápagos Islands", true, false, 0, 0, Yields::ZERO),
        (
            "Pantanal",
            false,
            true,
            2,
            -2,
            Yields::whole(2, 0, 0, 0, 2, 0),
        ),
        (
            "Chocolate Hills",
            false,
            true,
            2,
            3,
            Yields::whole(1, 2, 0, 1, 0, 0),
        ),
        (
            "Cliffs of Dover",
            false,
            true,
            1,
            0,
            Yields::whole(2, 0, 3, 0, 3, 0),
        ),
        ("Mount Everest", false, false, 0, 0, Yields::ZERO),
    ] {
        let (sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            for x in 4..=7 {
                if water {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
                if x == 5 || x == 6 {
                    w.set_natural_wonder(plot(x), kind(name));
                }
            }
            spawn(
                w,
                A,
                if water {
                    UnitKind::Galley
                } else {
                    UnitKind::Warrior
                },
                4,
            )
        });
        let s = sim.state();
        for (from, to) in [(4, 5), (7, 6)] {
            let step = movement::evaluate_step(
                c6_sim::World::from_parts(r, s, sim.runtime()),
                u,
                plot(from),
                plot(to),
                false,
                false,
            );
            assert_eq!(step.is_ok(), passable, "{name} {step:?}");
            if passable {
                assert_eq!(
                    step.unwrap().cost,
                    MovementPoints::from_whole(cost),
                    "{name}"
                );
            }
            assert_eq!(combat::terrain_defense_bonus(r, s, plot(to)), defense);
            assert_eq!(
                economy::plot_yields(r, s, plot(to), Some(A)),
                yields,
                "{name}"
            );
            if !passable {
                // The two impassable halves cannot yield to one another.
                // The unblocked neighbor still gets the adjacency.
                let adjacent = r.natural_wonders[kind(name).index()].adjacent;
                let base = s.board().terrain(plot(from)).base_yields();
                assert_eq!(
                    economy::plot_yields(r, s, plot(from), Some(A)),
                    base + adjacent
                );
            }
            assert_eq!(parks::appeal(r, s, plot(to)), 5);
        }
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.natural_wonder(plot(5)), Some(kind(name)));
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .natural_wonder(plot(5)),
            None
        );
    }
}

#[test]
fn terrain_doubles_once_but_district_adjacency_counts_each_neighbor() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        let target = plot(7);
        w.set_terrain(target, Terrain::Plains, true);
        w.set_feature(target, Feature::Woods);
        let [a, b, ..] = w.state().board().geometry().neighbors_raw(target);
        for p in [a, b] {
            w.set_natural_wonder(p, kind("Torres del Paine"));
        }
        assert_eq!(
            economy::plot_yields(r, w.state(), target, None),
            Yields::whole(2, 5, 0, 0, 0, 0)
        );
        for p in [a, b] {
            w.set_natural_wonder(p, kind("Pamukkale"));
        }
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, target),
            Yields::ZERO
        );
        w.claim_plot_for_city(city, target);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), DistrictKind::HolySite, target).faith,
            600
        );
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, target).science,
            400
        );
        w.set_natural_wonder(a, kind("Eye of the Sahara"));
        assert_eq!(
            economy::plot_yields(r, w.state(), a, None),
            Yields::whole(0, 2, 0, 1, 0, 0)
        );
        w.set_world_era(Era::Atomic);
        assert_eq!(
            economy::plot_yields(r, w.state(), a, None),
            Yields::whole(0, 3, 0, 4, 0, 0)
        );
    });
}

#[test]
fn zhangye_points_and_pamukkale_amenities_require_ownership_but_do_not_stack_per_tile() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let c = found(w, A, 2);
        found(w, B, 17);
        let next = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(2), Direction::NorthEast)
            .unwrap();
        for p in [plot(3), next] {
            w.set_natural_wonder(p, kind("Zhangye Danxia"));
        }
        great_people::settle_great_people(w, A);
        for class in [GreatPersonClass::Merchant, GreatPersonClass::General] {
            assert_eq!(
                w.state().players().get(A).unwrap().gp_points[class as usize],
                200
            );
        }
        let base = economy::city_net_amenities(r, w.state(), c);
        for p in [plot(3), next] {
            w.set_natural_wonder(p, kind("Pamukkale"));
        }
        w.recompute_fresh_water();
        assert!(w.state().board().has_fresh_water(plot(2)));
        assert_eq!(economy::city_net_amenities(r, w.state(), c), base + 1);
    });
}

#[test]
fn adjacent_land_healing_and_construction_multipliers_apply_at_settlement() {
    let r = stock_rules();
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.set_natural_wonder(plot(4), kind("Ik-Kil"));
        w.set_natural_wonder(plot(6), kind("Dead Sea"));
        w.set_terrain(plot(6), Terrain::Coast, false);
        w.set_feature(plot(6), Feature::Lake);
        w.recompute_fresh_water();
        assert!(w.state().board().has_fresh_water(plot(5)));
        assert!(w.state().board().has_fresh_water(plot(7)));
        let unit = spawn(w, A, UnitKind::Warrior, 5);
        w.edit_unit(unit, |u| u.hp = 10);
        w.edit_player_facts(A, |p| {
            p.techs.insert(
                r.district(DistrictKind::Campus)
                    .prereq_tech
                    .unwrap()
                    .index(),
            );
        });
        w.edit_player(A, |p| {
            p.set_current_tech(Some(c6_core::TechKind::Rocketry));
            p.set_current_civic(Some(r.civics.last().unwrap().kind));
        });
        (city, unit)
    });
    set(
        &mut sim,
        city,
        District {
            kind: DistrictKind::Campus,
            plot: plot(3),
        },
    );
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (150, 0));
    sim.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    assert_eq!(sim.state().units().get(unit).unwrap().hp, 100);
}

#[path = "training.rs"]
mod training;

#[path = "dlc.rs"]
mod dlc;
