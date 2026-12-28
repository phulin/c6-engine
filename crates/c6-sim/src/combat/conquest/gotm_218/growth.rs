use super::*;
use c6_state::{CitizenFocus, WorldMut, entities::GrowthNotices};

fn city(w: &mut WorldMut<'_>, center: u32) -> c6_core::CityId {
    let (r, ids) = stock_rules();
    let owner = PlayerId::new(0);
    w.set_active_player(owner);
    lifecycle::apply_found_city(
        r,
        ids,
        w,
        owner,
        UnitId::NONE,
        PlotId::new(center),
        String::new(),
    )
}

#[test]
fn gotm_218_growth_notices_follow_the_applied_rate_and_survive_reload() {
    let (r, _) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    let rt = SimRuntime::rebuild(w.state());
    let mut opening = economy::OpeningYields {
        food_q8: 17 * 256,
        amenities: -1,
        ..Default::default()
    };
    economy::settle_opening(r, &mut w, &rt, id, opening).unwrap();
    let c = w.state().cities().get(id).unwrap();
    assert_eq!((c.population, c.food_stored), (8, 8800));
    let expected = GrowthNotices {
        starvation: Some(147),
        ..prior
    };
    assert_eq!(c.growth_notices, expected);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut w = s.world_mut(&mut log);
    // Independent reminders at exactly ten turns even when there
    // is enough stored food to avoid a further population loss.
    let mut expected = expected;
    for turn in [149, 150, 154, 155, 156, 157] {
        w.set_turn(turn);
        opening.food_q8 = (if turn <= 155 { 16 } else { 15 }) * 256;
        economy::settle_opening(r, &mut w, &rt, id, opening).unwrap();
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
    let (r, _) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let id = city(&mut w, 3733);
    let rt = SimRuntime::rebuild(w.state());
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
    economy::settle_opening(r, &mut w, &rt, id, opening).unwrap();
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
        let step = economy::settle_opening(r, &mut w, &rt, id, opening).unwrap();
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
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    w.set_resource(p(3852), ids.fish);
    w.set_improvement(p(3852), ids.fishing_boats);
    w.set_resource(p(3599), ids.wheat);
    w.set_improvement(p(3599), ids.farm);
    w.set_improvement(p(3600), ids.mine);
    for n in [3769, 3853, 3936] {
        w.set_improvement(p(n), ids.kampung);
    }
    w.set_improvement(
        p(3686),
        r.improvements
            .iter()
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
    let builder = world::spawn_unit(r, &mut w, owner, ids.builder, p(3600), None);
    let rt = SimRuntime::rebuild(w.state());
    let plan = prepare_builder_action(
        r,
        w.state(),
        owner,
        builder,
        BuilderAction::RemoveImprovement,
    )
    .unwrap();
    apply_builder_action(r, &mut w, &rt, owner, plan);
    assert_eq!(&economy::city_output_whole(r, w.state(), id)[..2], &[14, 9]);
    w.set_turn(147);
    economy::settle_city_activation(r, &mut w, &rt, id);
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
