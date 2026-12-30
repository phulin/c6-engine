use super::*;
use crate::progression::ages;
use c6_rules::Era;

#[test]
#[ignore = "requires GOTM 222 pair, moments and score tables"]
fn gotm_222_score_sources_and_boundaries() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let tables = read("C6_GOTM_222_SCORES");
    let rows = moments.as_array().unwrap();
    let at = |turn: usize| pair["graphs"]["ERASCORE"][turn - 1][1].as_f64().unwrap() as u32;
    let historic = |start, end| {
        rows.iter()
            .filter(|m| m["seat"] == 0 && (start..end).contains(&num(&m["turn"])))
            .map(|m| num(&m["score"]))
            .sum::<u32>()
    };
    let residuals: Vec<_> = (48..88)
        .filter_map(|t| {
            let points = at(t + 1) - at(t) - historic(t as u32, t as u32 + 1);
            (points != 0).then_some((t, points))
        })
        .collect();
    assert_eq!(
        residuals,
        [
            (48, 1),
            (63, 1),
            (67, 1),
            (74, 1),
            (77, 1),
            (78, 1),
            (83, 1),
            (85, 3)
        ]
    );
    // Feed the recorded historic credits, not simulated orders. The three
    // tables assign all non-moment points to just two eligible ages.
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let mut start = 1;
    let (r, _) = stock_rules();
    for (turn, era, age, name) in [
        (48, Era::Classical, Age::Normal, "NORMAL"),
        (88, Era::Medieval, Age::Golden, "GOLDEN"),
        (128, Era::Renaissance, Age::Golden, "GOLDEN"),
        (168, Era::Industrial, Age::Dark, "DARK"),
        (208, Era::Modern, Age::Heroic, "HEROIC"),
    ] {
        let moment = format!("MOMENT_GAME_ERA_STARTED_WITH_{name}_AGE");
        assert!(
            rows.iter()
                .any(|m| m["seat"] == 0 && m["turn"] == turn && m["kind"] == moment)
        );
        w.award_era_score(actor, historic(start, turn), None);
        start = turn;
        let before = w.state().players().get(actor).unwrap().ages.scores();
        assert_eq!(before.total, at(turn as usize));
        if turn == 128 {
            assert_eq!(
                ages::thresholds(w.state().players().get(actor).unwrap()).1,
                before.total
            );
        }
        ages::advance(&mut w, era);
        let a = w.state().players().get(actor).unwrap().ages;
        assert_eq!(a.age, age);
        assert_eq!(a.previous_scores[0], before);
        assert_eq!(a.scores(), before);
        // Supply the observed empire size for the next threshold. There are
        // no city commands in this isolated score reconstruction.
        w.edit_age(actor, |a| {
            a.era_start_shift = num(&pair["turns"][turn as usize - 1]["cities"]) as i32 - 1;
            if turn == 48 {
                a.dedications.insert(Dedication::FreeInquiry as usize);
            }
            if turn == 168 {
                a.dedications.insert(Dedication::HeartbeatOfSteam as usize);
            }
        });
        for (key, source, boundary) in [
            ("eureka", EraQuest::Eureka, 48),
            ("science_building", EraQuest::ScienceBuilding, 48),
            ("industrial_building", EraQuest::IndustrialBuilding, 168),
        ] {
            if turn == boundary {
                for _ in 0..num(&tables["current"][0][key]) {
                    ages::quests::award(r, &mut w, actor, source);
                }
            }
        }
    }
    w.award_era_score(actor, historic(start, 212), None);
    let a = w.state().players().get(actor).unwrap().ages;
    for (key, score, total) in [
        ("current", a.scores(), 183),
        ("previous", a.previous_scores[0], 168),
        ("previous_previous", a.previous_scores[1], 99),
    ] {
        let row = &tables[key][0];
        assert_eq!(score.total, total);
        assert_eq!(
            row.as_object().unwrap().values().map(num).sum::<u32>(),
            total
        );
        assert_eq!(score.moments(), num(&row["historic_moment"]));
        assert_eq!(score.quests.points(EraQuest::Eureka), num(&row["eureka"]));
        assert_eq!(
            score.quests.points(EraQuest::ScienceBuilding),
            num(&row["science_building"])
        );
        assert_eq!(
            score.quests.points(EraQuest::IndustrialBuilding),
            num(&row["industrial_building"])
        );
    }
    let copy: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(copy.players().get(actor).unwrap().ages, a);
}
