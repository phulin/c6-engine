//! Conditional Science ledger. The saved flags do not date the Eurekas,
//! and the graphs do not identify the research queue or starting balance.
use super::*;
use crate::progression::{activate_era, boost_tech, credit_science_q8};
use crate::state::income::TICK;
use c6_core::{ImprovementKind, TechKind};

const ACTOR: PlayerId = PlayerId::new(0);

fn science(d: &Value, turn: usize) -> i64 {
    let row = &d["graphs"]["SCIENCEPERTURN"][turn - 1];
    assert_eq!(row[0], turn);
    (row[1].as_f64().unwrap() * 256.) as i64
}

pub(super) fn prepare(d: &Value, w: &mut WorldMut<'_>) {
    let r = stock_rules();
    assert_eq!(w.state().turn(), 79);
    let tech = TechKind::Apprenticeship;
    assert_eq!(r.tech(tech).collection_index, 20);
    let p = w.player_mut(ACTOR).unwrap();
    assert!(!p.tech_boosts.contains(tech.index()));
    p.set_science_overflow(0);
    p.set_tech_queue(&[tech, TechKind::Sailing]);

    // Supply earlier clearance without inferring the chop recipient.
    let site = PlotId::new(2825);
    assert_eq!(d["end"]["plots"][2825]["im"], "IMPROVEMENT_MINE");
    w.set_feature(site, c6_rules::Feature::None);
    let builder = crate::world::spawn_unit(w, ACTOR, c6_core::UnitKind::Builder, site, None);
    assert_eq!(
        economy::can_build_improvement(r, w.state(), ACTOR, builder, ImprovementKind::Mine),
        Ok(site)
    );
    economy::apply_build_improvement(w, builder, site, ImprovementKind::Mine);
    let p = w.state().players().get(ACTOR).unwrap();
    assert!(p.tech_boosts.contains(tech.index()));
    assert_eq!(p.tech_progress_precise(tech.index()), 143 * 256 * TICK);
    for turn in 79..=83 {
        w.set_turn(turn);
        assert_eq!(credit_science_q8(w, ACTOR, science(d, turn as usize)), None);
    }
}

pub(super) fn complete(d: &Value, w: &mut WorldMut<'_>, cities: &[CityId]) {
    let r = stock_rules();
    let tech = TechKind::Apprenticeship;
    let event = &d["apprenticeship"];
    w.set_turn(num(&event["turn"]));
    activate_era(w, ACTOR);
    for row in event["earlier"].as_array().unwrap() {
        assert!(num(&row[1]) < w.state().turn());
        w.player_mut(PlayerId::new(num(&row[0])))
            .unwrap()
            .techs
            .insert(tech.index());
    }
    let mines = [2488, 2825, 2996].map(PlotId::new);
    let plots = |s: &GameState| {
        mines.map(|q| {
            assert_eq!(s.board().improvement(q), Some(ImprovementKind::Mine));
            economy::plot_yields(r, s, q, Some(ACTOR)).production
        })
    };
    let production = |s: &GameState| {
        cities
            .iter()
            .map(|&city| {
                economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), city).production_q8
                    / 256
            })
            .collect::<Vec<_>>()
    };
    let before = plots(w.state());
    let base = production(w.state());
    assert_eq!(credit_science_q8(w, ACTOR, science(d, 84)), Some(tech));
    assert_eq!(plots(w.state()), before.map(|v| v + 100));
    let p = w.state().players().get(ACTOR).unwrap();
    assert_eq!(p.techs.count(), d["turns"][84]["techs"]);
    assert_eq!(p.science_overflow_precise(), (8 * 256 + 23) * TICK);
    assert_eq!(
        p.ages.era_score,
        num(&d["turns"][83]["era"]) + num(&event["points"])
    );
    assert_eq!(p.ages.era_score, d["turns"][84]["era"]);
    // With the T79 jobs held fixed, these Mines alone cannot account for
    // the observed changes, including Boston's gain with no surviving Mine.
    let gains: Vec<_> = production(w.state())
        .iter()
        .zip(base)
        .map(|(a, b)| a - b)
        .collect();
    let recorded = [0, 1, 2, 3, 4].map(|j| {
        let row = &report(d, &d["cities"][j])["Production"];
        row["85"].as_i64().unwrap() - row["84"].as_i64().unwrap()
    });
    assert_eq!(recorded, [-1, 3, 1, 2, -1]);
    assert_eq!(gains, [1, 2, 0, 0, 0]);

    w.set_turn(85);
    // Sailing is the missing Ancient item under the supplied earlier tree.
    if !w
        .state()
        .players()
        .get(ACTOR)
        .unwrap()
        .tech_boosts
        .contains(TechKind::Sailing.index())
    {
        assert!(boost_tech(w, ACTOR, TechKind::Sailing));
    }
    assert_eq!(
        credit_science_q8(w, ACTOR, science(d, 85)),
        Some(TechKind::Sailing)
    );
    assert_eq!(
        w.state().players().get(ACTOR).unwrap().techs.count(),
        d["turns"][85]["techs"]
    );
    w.set_turn(86);
    let second = cities[1];
    let pop = num(&report(d, &d["cities"][1])["Population"]["87"]) as u16;
    let previous = w.state().cities().get(second).unwrap().population;
    assert_eq!((previous, pop), (6, 7));
    w.edit_city(second, |c| c.population = pop);
    economy::citizens::population_changed(w, second, previous);
    let plot = PlotId::new(num(&d["opening_sites"][15][1]));
    assert_eq!(
        d["cities"][1]["districts"][3]["type"],
        "DISTRICT_INDUSTRIAL_ZONE"
    );
    if w.state().board().city_owner(plot).is_none() {
        economy::borders::annex(w, second, plot);
    }
    reserve(d, w, second, 15, c6_core::DistrictKind::IndustrialZone);
}
