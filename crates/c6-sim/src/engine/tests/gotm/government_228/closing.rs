//! Opening scores and the four enacted tiers in 791528.
use super::*;
use crate::lifecycle::{ScoreBreakdown, live_score, victory_score};
use crate::state::{MomentKey, reports::GovernmentEvent};
use c6_core::GovernmentKind;

const US: PlayerId = PlayerId::new(0);

fn scores(d: &Value) -> ScoreBreakdown {
    assert!(d["religion_turn"].is_null());
    let mut result = ScoreBreakdown::default();
    for row in d["turns"].as_array().unwrap() {
        let turn = num(&row["turn"]);
        let specialties = d["graphs"]["TOTALDISTRICTSBUILT"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| num(&entry[0]) < turn)
            .map(|entry| entry[1].as_f64().unwrap() as u32)
            .sum();
        // The final summary already includes the completed civic identified
        // in Player::Culture. The score was taken before DoCulture.
        let wonders = num(&row["wonders"]);
        result = ScoreBreakdown {
            cities: num(&row["cities"]),
            population: row["population"].as_array().unwrap().iter().map(num).sum(),
            specialty_districts: specialties,
            buildings: num(&row["buildings"]) + wonders,
            wonders,
            great_people: num(&row["people"]),
            technologies: num(&row["techs"]),
            civics: num(&row["civics"]) - u32::from(turn == num(&d["end"]["turn"])),
            era_score: num(&row["era"]),
            ..Default::default()
        };
        assert_eq!(result.total(), row["score"], "T{turn}");
    }
    result
}

#[test]
#[ignore = "requires the prepared GOTM 228 collections and government moments"]
fn gotm_228_government_moments_and_closing_score() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let expected = scores(&d);
    assert_eq!(expected.total(), 1199);
    let r = stock_rules();
    let mut state = final_map(&d);
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = state.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    // Exercise the four tier transitions in isolation on the closing map.
    // The intervening policy choices and government reviews are unknown.
    w.remember_moment(PlayerId::new(3), MomentKey::GovernmentTier(1));
    let rows = d["government_moments"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for row in &rows[..3] {
        let g = &r.governments[num(&row["index"]) as usize];
        w.set_turn(num(&row["turn"]));
        w.set_world_era(match row["era"].as_str().unwrap() {
            "classical" => Era::Classical,
            "medieval" => Era::Medieval,
            "industrial" => Era::Industrial,
            _ => unreachable!(),
        });
        let p = w.player_mut(US).unwrap();
        p.civics.insert(g.prereq_civic.unwrap().index());
        p.policy_unlocked_this_turn = true;
        government::can_adopt_government(r, w.state(), US, g.kind).unwrap();
        government::adopt(&mut w, US, g.kind);
    }
    w.set_turn(203);
    let digital = r
        .government(GovernmentKind::DigitalDemocracy)
        .prereq_civic
        .unwrap();
    let future = r
        .civics
        .iter()
        .find(|c| c.key == "near_future_governance")
        .unwrap()
        .kind;
    let p = w.player_mut(US).unwrap();
    p.era = Era::Information;
    for k in d["techs"].as_array().unwrap() {
        p.techs
            .insert(r.techs.iter().find(|t| k == &t.key).unwrap().kind.index());
    }
    for k in d["civics"].as_array().unwrap() {
        let c = r.civics.iter().find(|c| k == &c.key).unwrap().kind;
        if c != digital {
            p.civics.insert(c.index());
        }
    }
    let mut late = vec![];
    for c in d["cities"].as_array().unwrap() {
        let plot = num(&c["plot"]);
        let id = w.state().city_at_plot(PlotId::new(plot)).unwrap().0;
        w.edit_city(id, |v| v.population = num(&c["pop"]) as u16);
        for b in c["buildings"].as_array().unwrap() {
            let name = b.as_str().unwrap()[9..].to_ascii_lowercase();
            let key = match name.as_str() {
                "walls" => "ancient_walls",
                "castle" => "medieval_walls",
                other => other,
            };
            let kind = r
                .buildings
                .iter()
                .find(|v| v.key == key)
                .unwrap_or_else(|| panic!("{key}"))
                .kind;
            // Same two inferred completions as the Merchant point control.
            if matches!((plot, key), (2905, "bank") | (3329, "stock_exchange")) {
                late.push((id, kind));
            } else if !w.state().cities().get(id).unwrap().has_building(kind) {
                w.add_city_building(id, kind);
            }
        }
    }
    let recruits = d["recruitment"].as_array().unwrap();
    let past = |row: &Value| crate::state::great_people::Past {
        turn: num(&row["turn"]),
        cost: num(&row["cost"]) as i32,
        person: individuals()
            .find(|(_, p)| row["person"] == p.key)
            .unwrap()
            .0,
        recipient: Some((US, UnitId::NONE)),
    };
    let (ada, prior) = recruits.split_last().unwrap();
    w.great_people_mut().past.extend(prior.iter().map(past));
    w.edit_age(US, |a| a.era_score = expected.era_score);
    assert_eq!(live_score(r, w.state(), US), expected);
    let score = victory_score(r, w.state(), US);
    w.player_mut(US).unwrap().save_score(203, score);
    // Supply the recorded completion and overflow directly. Neither
    // the previous overflow nor the opening civic progress is available.
    let p = w.player_mut(US).unwrap();
    p.civics.insert(digital.index());
    p.set_culture_overflow_precise(
        i64::from(num(&d["culture_overflow"])) * crate::state::income::TICK,
    );
    p.policy_unlocked_this_turn = true;
    for (id, kind) in late {
        w.add_city_building(id, kind);
    }
    assert_eq!(ada["turn"], 203);
    assert_eq!(num(&ada["moment"]["serial"]) + 1, num(&rows[3]["serial"]));
    w.great_people_mut().past.push(past(ada));
    w.award_era_score(US, num(&ada["moment"]["score"]), None);
    assert_eq!(live_score(r, w.state(), US).total(), 1210);
    // Isolate the Inspiration with final travel flows held fixed. The last
    // domestic sample predates both the civic completion and enactment.
    let majors = d["major_culture"].as_array().unwrap();
    let mut departed = 0;
    for (i, row) in majors.iter().enumerate().skip(1) {
        let other = PlayerId::new(i as _);
        w.set_met(US, other);
        w.player_mut(other).unwrap().cumulative_tourism[0] =
            i64::from(num(&row["tourism_q8"][0]) / 256);
        departed += num(&row["visitors"][0]);
    }
    let end = &majors[0];
    let p = w.player_mut(US).unwrap();
    p.tourism.departed = departed as i32;
    p.tourism.last_domestic = num(&end["last_domestic"]) as i32;
    p.set_lifetime_culture_precise(
        i64::from(num(&end["lifetime_q8"]) - num(&d["future_progress"]))
            * crate::state::income::TICK,
    );
    assert_eq!(
        crate::progression::culture::domestic_tourists(w.state(), US),
        516
    );
    government::can_adopt_government(r, w.state(), US, GovernmentKind::DigitalDemocracy).unwrap();
    government::adopt(&mut w, US, GovernmentKind::DigitalDemocracy);
    let events = w
        .runtime_mut()
        .take_notices()
        .into_iter()
        .collect::<Vec<_>>();
    assert!(
        matches!(events.as_slice(),[
        crate::Notice::ResearchBoosted {reward:c6_rules::boosts::Reward::Inspiration(k),progress_before:0,..},
        crate::Notice::Government {event:GovernmentEvent::GovernmentChanged(g),..}
    ] if *k==future && *g==GovernmentKind::DigitalDemocracy),
        "{events:?}"
    );
    assert_eq!(w.state().players().get(US).unwrap().ages.era_score, 246);
    let p = w.state().players().get(US).unwrap();
    assert_eq!(
        p.civic_progress_precise(future.index()),
        i64::from(num(&d["future_progress"])) * crate::state::income::TICK
    );
    assert_eq!(
        p.culture_overflow_precise(),
        290031 * crate::state::income::TICK
    );
    assert_eq!(
        p.lifetime_culture_precise(),
        i64::from(num(&end["lifetime_q8"])) * crate::state::income::TICK
    );
    assert_eq!(p.tourism.last_domestic, 513);
    assert_eq!(
        crate::progression::culture::domestic_tourists(w.state(), US),
        i64::from(num(&end["domestic"]))
    );
    assert_eq!(live_score(r, &state, US).total(), 1213);
    let mut loaded: GameState =
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    assert_eq!(loaded.government_moments(US).count(), 4);
    for (i, (moment, row)) in loaded.government_moments(US).zip(rows).enumerate() {
        assert_eq!(moment.turn, row["turn"]);
        assert_eq!(moment.government.index(), row["index"]);
        assert_eq!(r.government(moment.government).key, row["government"]);
        assert_eq!(moment.tier as usize, i + 1);
        assert_eq!(moment.world_first, i > 0);
        assert_eq!(moment.era_score, row["points"]);
        assert_eq!(
            format!("{:?}", moment.world_era).to_ascii_lowercase(),
            row["era"]
        );
    }
    assert_eq!(victory_score(r, &loaded, US), 1199);
    loaded.world_mut(&mut context).set_turn(204);
    assert_eq!(victory_score(r, &loaded, US), 1213);
}
