//! Production bounds from the T88–99 records at 1510.
use super::*;
use c6_core::CityId;
use c6_state::WorldMut;

pub(super) fn harvest(w: &mut WorldMut<'_>, city: CityId, plot: PlotId, amount: i32) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let unit = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
    let plan = economy::actions::prepare_builder_action(
        r,
        w.state(),
        actor,
        unit,
        economy::actions::BuilderAction::RemoveFeature,
    )
    .unwrap();
    assert_eq!(plan.city, city);
    assert_eq!(
        (plan.yields.food, plan.yields.production),
        (100 * amount, 100 * amount)
    );
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        economy::actions::apply_builder_action(r, w, &rt, actor, plan),
        None
    );
}

pub(super) fn compare(pair: &Value, state: &GameState, city: CityId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let record = report(pair, &pair["cities"][1]);
    assert_eq!(
        pair["end"]["plots"][1509]["wonder_type"],
        "BUILDING_TEMPLE_ARTEMIS"
    );
    assert_eq!(record["WondersConstructed"]["99"], 0);
    assert_eq!(record["WondersConstructed"]["100"], 1);
    let kind = r
        .wonders
        .iter()
        .find(|k| k.key == "temple_artemis")
        .unwrap()
        .kind;
    let item = ProductionItem::Wonder {
        kind,
        plot: PlotId::new(1509),
    };
    // Keep the natural carry, then isolate a fresh queue with no
    // investment. The recorded Production values omit fractions.
    for (carry, chop, finish) in [
        (true, true, Some(98)),
        (false, true, Some(99)),
        (false, false, None),
    ] {
        let mut s = state.clone();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(economy::settle_city_activation(r, &mut w, &rt, city), None);
        assert_eq!(
            w.state().cities().get(city).unwrap().production_overflow,
            1900
        );
        if !carry {
            w.edit_city(city, |c| {
                c.production_overflow = 0;
                c.overflow_fraction = 0;
            });
        }
        order(&mut w, city, item);
        let mut completed = None;
        for turn in 88..=99 {
            w.set_turn(turn);
            if turn == 88 {
                w.set_world_era(c6_rules::Era::Medieval);
                crate::progression::activate_era(r, &mut w, actor);
            }
            let prior = w.state().players().get(actor).unwrap().ages.era_score;
            let rt = SimRuntime::rebuild(w.state());
            let result = if turn <= 90 {
                let c = w.state().cities().get(city).unwrap();
                let t = turn.to_string();
                assert_eq!(record["Population"][&t], c.population);
                assert_eq!(
                    record["DistrictsConstructed"][&t],
                    c.districts.len() + c.wonder_districts.len()
                );
                for (key, value) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
                    .into_iter()
                    .zip(economy::city_output_whole(r, w.state(), city))
                {
                    assert_eq!(record[key][&t], value, "T{turn} {key}");
                }
                economy::settle_city_activation(r, &mut w, &rt, city)
            } else {
                let amount = num(&record["Production"][turn.to_string()]) as i32;
                economy::credit_production(r, &mut w, &rt, city, 100 * amount)
            };
            if turn == 90 {
                let mut p = w.player_mut(actor).unwrap();
                p.insert_tech(i.engineering);
                let stats = &pair["turns"][89]["stats"];
                assert_eq!(stats["TechsAcquired"], p.techs.count());
                assert_eq!(stats["CivicsAcquired"], p.civics.count());
                if chop {
                    assert_eq!(pair["start"]["plots"][1436]["f"], "FEATURE_JUNGLE");
                    assert_eq!(pair["end"]["plots"][1436]["im"], "IMPROVEMENT_MINE");
                    harvest(&mut w, city, PlotId::new(1436), 28);
                }
                assert_eq!(record["Population"]["91"], 7);
                assert_eq!(
                    w.state().cities().get(city).unwrap().population,
                    if chop { 7 } else { 6 }
                );
            }
            if let Some(produced) = result {
                assert_eq!(produced, item);
                assert_eq!(
                    w.state().players().get(actor).unwrap().ages.era_score - prior,
                    3
                );
                let tourism =
                    crate::progression::culture::city_tourism_per_turn(r, w.state(), city).unwrap();
                assert_eq!(record["Tourism"]["100"], tourism);
                completed = Some(turn);
                break;
            }
        }
        assert_eq!(completed, finish);
        if finish.is_none() {
            assert_eq!(
                w.state().cities().get(city).unwrap().queue[0].progress,
                15400
            );
        }
    }
}
