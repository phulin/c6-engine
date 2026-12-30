use super::*;
use crate::WorldMut;
use crate::state::{CitizenFocus, entities::GrowthNotices};
use c6_core::{ImprovementKind, ResourceKind, UnitKind};

fn city(w: &mut WorldMut<'_>, center: u32) -> c6_core::CityId {
    let owner = PlayerId::new(0);
    w.set_active_player(owner);
    lifecycle::apply_found_city(w, owner, UnitId::NONE, PlotId::new(center), String::new())
}

#[test]
fn gotm_218_growth_notices_follow_the_applied_rate_and_survive_reload() {
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    city(&mut w, 3733);
    let id = city(&mut w, 3350);
    // Control housing separately from food. The submission retains all
    // four dates but only starvation is newly stamped this activation.
    let prior = GrowthNotices {
        starvation: None,
        food_focus: Some(145),
        housing: Some(118),
        amenities: Some(140),
    };
    w.edit_city(id, |c| {
        c.population = 9;
        c.engineers.housing = 8;
        c.growth_notices = prior;
    });
    w.set_turn(147);
    let mut opening = economy::OpeningYields {
        food_q8: 17 * 256,
        amenities: -1,
        ..Default::default()
    };
    economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
    let c = w.state().cities().get(id).unwrap();
    assert_eq!((c.population, c.food_stored), (8, 8800));
    let expected = GrowthNotices {
        starvation: Some(147),
        ..prior
    };
    assert_eq!(c.growth_notices, expected);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    // Independent reminders at exactly ten turns even when there
    // is enough stored food to avoid a further population loss.
    let mut expected = expected;
    for turn in [149, 150, 154, 155, 156, 157] {
        w.set_turn(turn);
        opening.food_q8 = (if turn <= 155 { 16 } else { 15 }) * 256;
        economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
        match turn {
            150 => expected.amenities = Some(turn),
            155 => expected.food_focus = Some(turn),
            157 => expected.starvation = Some(turn),
            _ => {}
        }
        assert_eq!(w.state().cities().get(id).unwrap().growth_notices, expected);
    }
}

#[test]
fn growth_notices_use_post_growth_housing_and_skip_food_advice_when_favored() {
    let r = stock_rules();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let id = city(&mut w, 3733);
    let pop = economy::city_housing(r, w.state(), id) as u16 - 2;
    w.set_turn(130);
    w.edit_city(id, |c| {
        c.population = pop;
        c.food_stored = economy::food_threshold_hundredths(pop) - 1;
    });
    let mut opening = economy::OpeningYields {
        food_q8: i64::from(2 * pop + 1) * 256,
        ..Default::default()
    };
    economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(c.population, pop + 1);
    assert_eq!(c.growth_notices.housing, Some(130));
    w.edit_city(id, |c| {
        c.citizen_focus = CitizenFocus::Food;
        c.loyalty = 25;
    });
    opening.food_q8 += 512;
    for turn in [139, 140] {
        w.set_turn(turn);
        let step = economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
        assert_eq!(step.food_change_q8, 0);
        let notices = w.state().cities().get(id).unwrap().growth_notices;
        assert_eq!(notices.housing, Some(if turn == 139 { 130 } else { 140 }));
        assert_eq!(notices.food_focus, (turn == 140).then_some(140));
        w.edit_city(id, |c| c.citizen_focus = CitizenFocus::Balanced);
    }
}

// A reconstruction, not a dated removal order. The bare hill has a
// historical Tourism entry, and the Builder remains on it in the save.
#[test]
fn gotm_218_hill_removal_can_leave_the_opening_job_until_growth() {
    use economy::actions::{BuilderAction, apply_builder_action, prepare_builder_action};
    let r = stock_rules();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = PlayerId::new(0);
    city(&mut w, 3733);
    let id = city(&mut w, 3685);
    let p = PlotId::new;
    for n in [3600, 3599, 3769, 3852, 3853, 3936] {
        w.claim_plot_for_city(id, p(n));
        w.set_terrain(
            p(n),
            if n >= 3769 {
                Terrain::Coast
            } else {
                Terrain::Plains
            },
            n == 3600,
        );
    }
    w.set_terrain(p(3685), Terrain::Grassland, true);
    w.set_river(p(3685), Direction::East);
    w.player_mut(owner).unwrap().complete_tech(
        r.techs
            .iter()
            .find(|t| t.key == "mass_production")
            .unwrap()
            .kind,
    );
    w.set_resource(p(3852), ResourceKind::Fish);
    w.set_improvement(p(3852), ImprovementKind::FishingBoats);
    w.set_resource(p(3599), ResourceKind::Wheat);
    w.set_improvement(p(3599), ImprovementKind::Farm);
    w.set_improvement(p(3600), ImprovementKind::Mine);
    for n in [3769, 3853, 3936] {
        w.set_improvement(p(n), ImprovementKind::Kampung);
    }
    w.set_improvement(
        p(3686),
        r.available_improvements()
            .find(|d| d.key == "alcazar")
            .unwrap()
            .kind,
    );
    for key in ["colonialism", "civil_engineering"] {
        w.player_mut(owner)
            .unwrap()
            .complete_civic(r.civics.iter().find(|c| c.key == key).unwrap().kind);
    }
    w.edit_city(id, |c| {
        c.population = 6;
        c.luxury_amenities = 2;
        c.worked_plots = [3686, 3769, 3852, 3853, 3600, 3936].map(p).to_vec();
        c.growth_notices.food_focus = Some(122);
        c.growth_notices.amenities = Some(143);
    });
    let builder = world::spawn_unit(&mut w, owner, UnitKind::Builder, p(3600), None);
    let plan = prepare_builder_action(
        r,
        w.state(),
        owner,
        builder,
        BuilderAction::RemoveImprovement,
    )
    .unwrap();
    apply_builder_action(&mut w, owner, plan);
    assert_eq!(&economy::city_output_whole(r, w.state(), id)[..2], &[14, 9]);
    w.set_turn(147);
    economy::settle_city_activation(&mut w, id);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(
        c.growth_notices,
        GrowthNotices {
            food_focus: Some(122),
            amenities: Some(143),
            ..Default::default()
        }
    );
    let mut jobs = c.worked_plots.clone();
    jobs.sort_unstable();
    assert_eq!(jobs, [3599, 3686, 3769, 3852, 3853, 3936].map(p));
    assert_eq!(&economy::city_output_whole(r, w.state(), id)[..2], &[16, 8]);
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_harvest_growth_and_kampung_projection() {
    use economy::actions::{
        BuilderAction::HarvestResource, apply_builder_action, prepare_builder_action,
    };
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218").unwrap()).unwrap(),
    )
    .unwrap();
    let end = &pair["end"]["plots"];
    let r = stock_rules();
    let owner = PlayerId::new(0);
    let p = PlotId::new;
    // Controlled operations. Fish survive in the submission, while Wheat
    // disappeared at an unknown date. Start both with an empty food bar.
    for (center, target, pop, techs, credit, stored) in [
        (3350, 3266, 8, 41, 11500, 2600),
        (3636, 3638, 5, 42, 11700, 6200),
    ] {
        let mut s = world_for_pair();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        city(&mut w, 3733);
        let id = city(&mut w, center);
        let plot = p(target);
        assert_eq!(end[plot.index()]["oc"], end[p(center).index()]["oc"]);
        w.edit_city(id, |c| c.population = pop);
        // Only the count and the early unlocks are relevant to this quote.
        for t in r.techs.iter().take(techs) {
            w.player_mut(owner).unwrap().techs.insert(t.kind.index());
        }
        let sea = target == 3638;
        if sea {
            for n in [3638, 3722] {
                let index = p(n).index();
                assert_eq!(end[index]["r"], "RESOURCE_FISH");
                assert_eq!(end[index]["t"], "TERRAIN_COAST");
                w.claim_plot_for_city(id, p(n));
                w.set_terrain(p(n), Terrain::Coast, false);
                w.set_resource(p(n), ResourceKind::Fish);
            }
            assert!(end[3638]["im"].is_null());
            assert_eq!(end[3722]["im"], "IMPROVEMENT_FISHING_BOATS");
            w.set_improvement(p(3722), ImprovementKind::FishingBoats);
        } else {
            assert_eq!(pair["start"]["plots"][3266]["r"], "RESOURCE_WHEAT");
            assert_eq!(end[3266]["im"], "IMPROVEMENT_ALCAZAR");
            assert!(end[3266]["r"].is_null());
            w.set_terrain(plot, Terrain::Plains, false);
            w.set_resource(plot, ResourceKind::Wheat);
        }
        let builder = world::spawn_unit(&mut w, owner, UnitKind::Builder, plot, None);
        w.edit_unit(builder, |u| u.embarked = sea);
        crate::visibility::refresh_all(&mut w);
        let plan = prepare_builder_action(r, w.state(), owner, builder, HarvestResource).unwrap();
        assert_eq!(plan.yields.food, credit);
        let kampung = |s: &GameState, action| {
            economy::projected_improvement_site(
                r,
                s,
                owner,
                plot,
                ImprovementKind::Kampung,
                action,
                false,
            )
            .is_ok()
        };
        assert!(!kampung(w.state(), None));
        assert_eq!(kampung(w.state(), Some(HarvestResource)), sea);
        apply_builder_action(&mut w, owner, plan);
        assert_eq!(kampung(w.state(), None), sea);
        let c = w.state().cities().get(id).unwrap();
        assert_eq!((c.population, c.food_stored), (pop + 1, stored));
        assert_eq!(c.growth_notices, GrowthNotices::default());
    }
}
