//! A candidate expenditure and harvest between the Monument and Campus.
use super::*;
use c6_core::CityId;
use c6_state::WorldMut;

pub(super) fn clear(pair: &Value, w: &mut WorldMut<'_>, city: CityId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let plot = PlotId::new(1649);
    assert_eq!(pair["start"]["plots"][1649]["f"], "FEATURE_FOREST");
    assert!(pair["end"]["plots"][1649]["f"].is_null());
    assert_eq!(pair["end"]["plots"][1649]["im"], "IMPROVEMENT_CAMP");
    assert_eq!(
        pair["end"]["plots"][1649]["oc"],
        pair["end"]["plots"][1798]["oc"]
    );
    let scouts = w
        .state()
        .players()
        .get(actor)
        .unwrap()
        .training_reports
        .iter()
        .filter(|(_, k, _)| *k == i.scout)
        .count();
    assert_eq!(scouts, 6);
    assert_eq!(pair["totals"]["UnitsTrainedByType"]["UNIT_SCOUT"], 7);
    let c = w.state().cities().get(city).unwrap();
    let food = (c.food_stored, c.food_fraction);
    let q = c.queue[0];
    assert_eq!((q.progress, q.fraction, q.cost), (7166, 26, 13100));
    let builder = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
    let plan = economy::actions::prepare_builder_action(
        r,
        w.state(),
        actor,
        builder,
        crate::BuilderAction::RemoveFeature,
    )
    .unwrap();
    assert_eq!(plan.city, city);
    assert_eq!((plan.yields.food, plan.yields.production), (0, 5200));
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        economy::actions::apply_builder_action(r, w, &rt, actor, plan),
        None
    );
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(food, (c.food_stored, c.food_fraction));
    assert_eq!(c.queue[0].progress, 12366);
    assert!(economy::can_build_improvement(r, w.state(), actor, builder, i.camp).is_err());
}

pub(super) fn camp(w: &mut WorldMut<'_>, city: CityId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let plot = PlotId::new(1649);
    let (id, u) = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.plot == plot && u.kind == i.builder)
        .unwrap();
    assert!(u.movement.is_zero());
    let mp = crate::movement::allowance(r, w.state(), u, plot, false);
    w.edit_unit(id, |u| {
        u.movement = mp;
        u.acted_this_turn = false;
    });
    assert_eq!(
        economy::can_build_improvement(r, w.state(), actor, id, i.camp),
        Ok(plot)
    );
    economy::apply_build_improvement(r, i, w, id, plot, i.camp);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!((c.production_overflow, c.overflow_fraction), (66, 26));
    order(w, city, ProductionItem::Building(i.library));
}

// Continue only this city. Keep the simulated food, housing and overflow.
pub(super) fn library(record: &Value, w: &mut WorldMut<'_>, city: CityId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    for turn in 87..=94 {
        w.set_turn(turn);
        if turn == 88 {
            w.set_world_era(c6_rules::Era::Medieval);
            crate::progression::activate_era(r, w, actor);
        }
        let t = turn.to_string();
        let c = w.state().cities().get(city).unwrap();
        let output = economy::city_output_whole(r, w.state(), city);
        let net = economy::city_net_amenities(r, w.state(), city);
        assert_eq!(
            net,
            match turn {
                87..=90 => 4,
                91..=93 => 6,
                _ => 5,
            }
        );
        assert_eq!(
            record["BuildingsConstructed"][&t],
            c.buildings.iter_ones().count()
        );
        assert_eq!(record["DistrictsConstructed"][&t], c.districts.len());
        assert_eq!(record["Population"][&t], c.population, "T{turn}");
        for (key, value) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
            .into_iter()
            .zip(output)
        {
            assert_eq!(record[key][&t], value, "T{turn} {key}");
        }
        if turn == 94 {
            break;
        }
        let rt = SimRuntime::rebuild(w.state());
        let done = economy::settle_city_activation(r, w, &rt, city);
        assert_eq!(
            done,
            (turn == 93).then_some(ProductionItem::Building(i.library)),
            "T{turn}"
        );
        policies::discoveries(w, actor, turn);
        if turn == 93 {
            // Automatic assignment also reaches five, with one more
            // production than the sample. Supply a lock on the former job.
            assert_eq!(
                economy::city_output_whole(r, w.state(), city),
                [13, 10, 3, 12, 5, 0]
            );
            let plot = PlotId::new(1799);
            assert_eq!(
                economy::citizens::next_lock(r, w.state(), actor, city, plot),
                Some(1)
            );
            economy::citizens::lock(r, w, city, plot, 1);
        }
        if turn == 90 {
            // Supply two more luxuries to test Ecstatic yields through growth.
            w.player_mut(actor)
                .unwrap()
                .free_luxuries_mut()
                .extend([(i.wine, 1), (i.diamonds, 1)]);
            economy::reconcile_luxury_amenities(r, w);
        }
    }
}

#[test]
#[ignore = "requires C6_GOTM_222_DISTRICTS from districts_222.py"]
fn gotm_222_opening_district_serials() {
    let rows: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222_DISTRICTS").unwrap()).unwrap(),
    )
    .unwrap();
    // Upper bits give creation order even when another district reused a slot.
    for (plot, serial, cost) in [
        (1578, 1, 0),
        (1510, 2, 0),
        (1651, 3, 83),
        (1798, 5, 0),
        (1653, 7, 131),
        (1648, 8, 131),
        (1509, 9, 1),
        (2026, 10, 0),
    ] {
        let row = &rows[plot.to_string()];
        assert_eq!(num(&row["uid"]) >> 16, serial);
        assert_eq!(row["cost"], cost);
    }
}
