//! Production bounds from the T88–99 records at 1510.
use super::*;
use crate::engine::dispatch::clear_unassigned_overflow;
use crate::modifiers::YieldBatch;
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
    // Bound the missing low eight bits. With a nine-point carry, the
    // T91–98 fractions must sum to four to finish before the T99 moment.
    for (carry, chop, fraction, finish) in [
        (19, true, 0, Some(98)),
        (19, true, 255, Some(98)),
        (9, true, 127, Some(99)),
        (9, true, 128, Some(98)),
        (9, false, 255, None),
    ] {
        let mut s = state.clone();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let overflow = |s: &GameState| {
            let c = s.cities().get(city).unwrap();
            (c.production_overflow, c.overflow_fraction)
        };
        // The partial opening stops before T87 activation. Compare its
        // unchecked idle carry with a forced human end to T86.
        assert_eq!(overflow(w.state()), (1000, 0));
        if carry != 19 {
            clear_unassigned_overflow(&mut w, actor);
        }
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(economy::settle_city_activation(r, &mut w, &rt, city), None);
        let plot = PlotId::new(1509);
        assert_eq!(w.state().board().feature(plot), Feature::Rainforest);
        order(&mut w, city, item);
        assert_eq!(w.state().board().feature(plot), Feature::None);
        // The T87 start precedes turn completion. This queue is assigned.
        clear_unassigned_overflow(&mut w, actor);
        assert_eq!(overflow(w.state()), (100 * carry, 0));
        let mut completed = None;
        for turn in 88..=99 {
            w.set_turn(turn);
            if turn == 88 {
                w.set_world_era(c6_rules::Era::Medieval);
                crate::progression::activate_era(r, &mut w, actor);
            }
            let p = w.state().players().get(actor).unwrap();
            let stats = &pair["turns"][turn as usize - 1]["stats"];
            assert_eq!(stats["TechsAcquired"], p.techs.count());
            assert_eq!(stats["CivicsAcquired"], p.civics.count());
            let prior = p.ages.era_score;
            let rt = SimRuntime::rebuild(w.state());
            let mut opening = economy::opening_yields(&mut YieldBatch::new(r, w.state()), city);
            let t = turn.to_string();
            if turn <= 90 {
                let c = w.state().cities().get(city).unwrap();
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
                assert_eq!(opening.production_q8, 9 * 256);
            } else {
                let amount = i64::from(num(&record["Production"][&t])) * 256 + fraction;
                opening.production_q8 = amount;
                opening.overflow_cap_q8 = amount;
                opening.yields.production = (amount * 100 / 256) as i32;
            }
            let result = economy::settle_opening(r, &mut w, &rt, city, opening)
                .unwrap()
                .completed;
            policies::discoveries(&mut w, actor, turn);
            if turn == 90 {
                let p = w.state().players().get(actor).unwrap();
                assert!(p.has_tech(i.construction) && p.has_tech(i.mathematics));
                assert!(!p.has_tech(i.engineering));
                assert_eq!(economy::actions::progress_percent(r, w.state(), actor), 21);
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
            let q = w.state().cities().get(city).unwrap().queue[0];
            assert_eq!(
                i64::from(q.progress) * 64 + i64::from(q.fraction),
                (163 * 256 + 9 * fraction) * 25
            );
        }
    }
}
