use super::*;
use c6_core::{ImprovementKind, UnitKind};
use c6_rules::weather::{DROUGHTS, STORMS, winds};
use c6_sim::economy::actions::{BuilderAction, prepare_builder_action};

#[test]
fn global_weather_scales_before_warming_and_combines_boundary_winds() {
    let weights: Vec<_> = STORMS
        .into_iter()
        .chain(DROUGHTS)
        .map(|e| e.weight(Intensity::Moderate, 192, 0.))
        .collect();
    assert_eq!(weights, [3, 0, 3, 0, 6, 1, 6, 1, 9, 2]);
    assert_eq!(STORMS[7].weight(Intensity::Moderate, 192, 1.), 1);
    assert_eq!(DROUGHTS[1].weight(Intensity::Heavy, 84 * 54, 1.), 225);
    assert_eq!(
        winds(0).collect::<Vec<_>>(),
        [
            (Direction::NorthWest, 1),
            (Direction::West, 1),
            (Direction::West, 1),
            (Direction::SouthWest, 1)
        ]
    );
    assert_eq!(winds(30).map(|(_, v)| v).sum::<u32>(), 10);
}

// A single valid center for the seven-tile drought footprint keeps the
// weighted draw independent of all other plots on this tiny map.
fn isolate(w: &mut WorldMut<'_>, p: PlotId) {
    let ring = w.state().board().geometry().neighbors_raw(p);
    for i in 0..192 {
        let q = PlotId::new(i);
        if p != q && !ring.contains(&q) {
            w.set_feature(q, Feature::Woods);
        }
    }
}

#[test]
fn drought_prevents_farm_repairs_and_ends_before_turn_seven() {
    let r = stock_rules();
    let (mut sim, builder) = prepared(|w, _| {
        isolate(w, plot(3));
        w.set_improvement(plot(3), ImprovementKind::Farm);
        spawn(w, A, UnitKind::Builder, 3)
    });
    let d = roll_round(&mut sim, |rng| (20..29).contains(&rng.below(2000))).unwrap();
    assert_eq!(
        (d.source, d.plot, d.end_turn),
        (Source::Drought, plot(3), 7)
    );
    assert!(sim.state().board().is_improvement_pillaged(plot(3)));
    for turn in 2..7 {
        assert_eq!(sim.state().turn(), turn);
        assert!(sim.state().climate().disasters.drought_at(plot(3)));
        assert_eq!(
            economy::plot_yields(r, sim.state(), plot(3), Some(A)).food,
            100
        );
        assert!(
            prepare_builder_action(r, sim.state(), A, builder, BuilderAction::RepairImprovement)
                .is_err()
        );
        assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) > 40), None);
    }
    assert!(!sim.state().climate().disasters.drought_at(plot(3)));
    assert_eq!(
        economy::plot_yields(r, sim.state(), plot(3), Some(A)).food,
        200
    );
    assert!(
        prepare_builder_action(r, sim.state(), A, builder, BuilderAction::RepairImprovement)
            .is_ok()
    );
}

#[test]
fn completed_aqueduct_prevents_food_penalty_but_not_drought_destruction() {
    let r = stock_rules();
    let (mut sim, builder) = prepared(|w, city| {
        isolate(w, plot(3));
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == DistrictRole::Aqueduct)
            .unwrap()
            .kind;
        economy::complete_item(
            w,
            city,
            District {
                kind,
                plot: plot(1),
            },
        );
        w.set_improvement(plot(3), ImprovementKind::Farm);
        spawn(w, A, UnitKind::Builder, 3)
    });
    let d = roll_round(&mut sim, |rng| {
        if !(29..31).contains(&rng.below(2000)) {
            return false;
        }
        rng.draw_index(1);
        rng.below(100) < 30
    })
    .unwrap();
    assert_eq!(d.end_turn, 12);
    assert!(sim.state().board().improvement(plot(3)).is_none());
    assert_eq!(
        economy::plot_yields(r, sim.state(), plot(3), Some(A)).food,
        200
    );
    assert_eq!(
        economy::can_build_improvement(r, sim.state(), A, builder, ImprovementKind::Farm),
        Err("improvement blocked by drought")
    );
}

#[test]
fn failed_storm_origin_keeps_history_and_never_rerolls() {
    let (mut sim, _) = prepared(|_, _| {});
    assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) < 3), None);
    let d = &sim.state().climate().disasters;
    assert_eq!(d.history.len(), 1);
    assert_eq!(d.history[0].source, Source::Blizzard);
    assert_eq!(d.history[0].plot, PlotId::NONE);
    assert!(d.storms.is_empty());
}

#[test]
fn moving_storm_resumes_from_checkpoints_then_retires_after_half_strength_turn() {
    let (mut sim, _) = prepared(|w, _| {
        w.set_terrain(plot(12), Terrain::Desert, false);
    });
    let d = roll_round(&mut sim, |rng| (3..6).contains(&rng.below(2000))).unwrap();
    assert_eq!(
        (d.source, d.plot, d.turn, d.end_turn),
        (Source::Dust, plot(12), 2, 5)
    );
    assert!(d.direction.is_some());
    let weather = &sim.state().climate().disasters;
    assert!(weather.storms[0].active);
    assert!(weather.storms[0].affected.is_empty());
    let mut track = vec![d.plot];
    for turn in 3..=4 {
        roll_round(&mut sim, |_| true);
        let d = sim.state().climate().disasters.history[0];
        assert_eq!(d.plot, plot(12));
        let s = sim.state();
        let weather = &s.climate().disasters;
        assert_eq!(s.turn(), turn);
        track.push(d.current);
        assert_eq!(weather.storms[0].turn_end_plots, track);
        assert_eq!(weather.storms[0].active, turn < 4);
        assert!(!weather.storms[0].affected.is_empty());
        for (i, p) in weather.storms[0].affected.iter().enumerate() {
            assert!(!weather.storms[0].affected[..i].contains(p));
        }
    }
    let final_record = sim.state().climate().disasters.history[0];
    assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) > 40), None);
    assert_eq!(sim.state().climate().disasters.history[0], final_record);
    // The only desert is still eligible even within 15 of the last storm.
    let again = roll_round(&mut sim, |rng| (3..6).contains(&rng.below(2000))).unwrap();
    assert_eq!((again.source, again.plot), (Source::Dust, plot(12)));
    assert_eq!(sim.state().climate().disasters.storms.len(), 2);
}

#[test]
fn category_five_hurricane_spares_japanese_units() {
    let (mut sim, unit) = prepared(|w, _| {
        use c6_sim::state::climate::Lowland;
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Hojo));
        for x in [4, 5] {
            w.set_terrain(plot(x), Terrain::Ocean, false);
        }
        w.set_lowland(plot(3), Lowland::OneMeter);
        w.set_improvement(plot(3), ImprovementKind::Farm);
        spawn(w, A, UnitKind::Warrior, 3)
    });
    let d = roll_round(&mut sim, |rng| rng.below(2000) == 19).unwrap();
    assert_eq!(
        (d.source, d.severity),
        (Source::Hurricane, Severity::Extreme)
    );
    assert_eq!(sim.state().units().get(unit).unwrap().hp, 100);
    assert!(
        sim.state().board().improvement(plot(3)).is_none()
            || sim.state().board().is_improvement_pillaged(plot(3))
    );
}

#[test]
fn late_drought_removes_guaranteed_whole_yields_and_rolls_the_fraction() {
    let (mut sim, _) = prepared(|w, _| {
        isolate(w, plot(3));
        w.edit_climate(|climate| climate.phase = 7);
        w.add_fertility(plot(3), Yields::whole(3, 0, 0, 0, 0, 0));
    });
    let d = roll_round(&mut sim, |rng| {
        if !(20..29).contains(&rng.below(2000)) {
            return false;
        }
        rng.draw_index(1);
        rng.below(100); // Specific improvement pillage.
        rng.below(100) < 35 // Three extra food × 45% = 1 + a 35% roll.
    })
    .unwrap();
    assert_eq!(d.fertility_added, -2);
    assert_eq!(sim.state().climate().disasters.fertility(plot(3)).food, 100);
}

#[test]
fn category_four_overrides_lowland_pillage_probability() {
    for lowland in [false, true] {
        let (mut sim, _) = prepared(|w, _| {
            w.set_terrain(plot(4), Terrain::Ocean, false);
            if lowland {
                w.set_lowland(plot(3), c6_sim::state::climate::Lowland::OneMeter);
            }
            w.set_improvement(plot(3), ImprovementKind::Farm);
        });
        let d = roll_round(&mut sim, |rng| {
            if !(13..19).contains(&rng.below(2000)) {
                return false;
            }
            rng.draw_index(1); // Ocean center.
            rng.below(5); // Preview at latitude -24.
            rng.below(40); // Citizen name.
            // Center, NE, E, SE and SW. Each land tile also rolls fertility.
            for _ in 0..29 {
                rng.below(100);
            }
            rng.below(100) >= 25 && rng.below(100) >= 50
        })
        .unwrap();
        assert_eq!((d.source, d.severity), (Source::Hurricane, Severity::Major));
        assert_eq!(
            sim.state().board().improvement(plot(3)),
            Some(ImprovementKind::Farm)
        );
        assert_eq!(
            sim.state().board().is_improvement_pillaged(plot(3)),
            lowland
        );
    }
}

#[test]
fn overlapping_droughts_keep_repairs_blocked_until_the_last_expiry() {
    let r = stock_rules();
    let (mut sim, builder) = prepared(|w, _| {
        isolate(w, plot(3));
        w.set_improvement(plot(3), ImprovementKind::Farm);
        spawn(w, A, UnitKind::Builder, 3)
    });
    for turn in [2, 3] {
        let d = roll_round(&mut sim, |rng| (20..29).contains(&rng.below(2000))).unwrap();
        assert_eq!((d.turn, d.plot, d.end_turn), (turn, plot(3), turn + 5));
        assert_eq!(d.tiles_damaged, 2);
    }
    for _ in 4..=7 {
        assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) > 40), None);
    }
    let s = sim.state();
    let droughts = &s.climate().disasters.droughts;
    assert!(!droughts[0].active && droughts[1].active);
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .repairable_improvement(plot(3)),
        None
    );
    assert!(prepare_builder_action(r, s, A, builder, BuilderAction::RepairImprovement).is_err());
    assert_eq!(roll_round(&mut sim, |rng| rng.below(2000) > 40), None);
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .repairable_improvement(plot(3)),
        Some(ImprovementKind::Farm)
    );
    sim.execute(
        A,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: BuilderAction::RepairImprovement,
        }),
    )
    .unwrap();
    assert!(!sim.state().board().is_improvement_pillaged(plot(3)));
}
