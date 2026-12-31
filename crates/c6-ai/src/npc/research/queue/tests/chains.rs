use super::*;
use c6_core::{CivicKind, TechKind};
use c6_sim::progression;
use c6_sim::state::{
    income::CENT,
    research::{Ballot, Entry},
};

fn ballot(techs: &[(TechKind, i32)], civics: &[(CivicKind, i32)]) -> Box<Ballot> {
    let r = stock_rules();
    let entry = |id, index, full: i32| Entry {
        id,
        index,
        next: id,
        turns: i32::from(full != 0),
        prereqs: Default::default(),
        solo: full,
        full,
        leaf: false,
    };
    let value = |i| {
        techs
            .iter()
            .find(|(k, _)| k.index() == i)
            .map_or(0, |(_, n)| *n)
    };
    Box::new(Ballot {
        techs: r
            .techs
            .iter()
            .enumerate()
            .map(|(i, d)| entry(i, d.collection_index, value(i)))
            .collect(),
        civics: civics
            .iter()
            .map(|&(c, n)| entry(c.index(), r.civic(c).collection_index, n))
            .collect(),
        ..Default::default()
    })
}

#[test]
fn globalization_and_robotics_vote_before_synthetic_technocracy() {
    let r = stock_rules();
    let (start, me) = minor();
    let mut s = start.snapshot();
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let global = civic("globalization");
    let synthetic = civic("synthetic_technocracy");
    let robotics = r.techs.iter().find(|t| t.key == "robotics").unwrap().kind;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.clear_research_reports(me);
    w.grant_civic(me, civic("social_media"));
    w.grant_civic(me, CivicKind::CodeOfLaws);
    w.set_civic_queue(me, &[CivicKind::ForeignTrade, global, synthetic]);
    w.set_tech_queue(me, &[TechKind::Mining, TechKind::Writing]);
    // A minor has copied both follow-up discoveries at cost minus one.
    w.set_civic_progress_precise(me, synthetic.index(), (3000 * 120 - 100) * CENT);
    w.set_tech_progress_precise(me, robotics.index(), (2155 * 120 - 100) * CENT);
    w.set_civic_progress_precise(me, global.index(), (2880 * 120 - 100) * CENT);

    w.set_research_ballot(
        me,
        ballot(
            &[(TechKind::Writing, 5)],
            &[(synthetic, 50), (CivicKind::ForeignTrade, 40)],
        ),
    );
    let rng = w.state().rng().gameplay;
    assert!(progression::boost_civic(&mut w, me, global));
    let p = w.state().players().get(me).unwrap();
    assert!(p.has_tech(robotics) && p.has_civic(synthetic));
    assert!(p.tech_queue().eq([TechKind::Writing]));
    assert!(p.civic_queue().eq([
        CivicKind::ForeignTrade,
        global,
        synthetic,
        synthetic,
        CivicKind::ForeignTrade
    ]));
    assert_eq!(w.state().rng().gameplay, rng);
}

#[test]
fn fallback_draw_precedes_an_intervening_gameplay_draw() {
    let (sim, me) = minor();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.grant_civic(me, CivicKind::CodeOfLaws);
    w.set_current_civic(me, Some(CivicKind::ForeignTrade));
    let military = stock_rules()
        .civics
        .iter()
        .find(|d| d.key == "military_tradition")
        .unwrap()
        .kind;
    let mut rng = w.state().rng().gameplay;
    let mut expected = vec![CivicKind::ForeignTrade];
    for (done, last) in [
        (CivicKind::Craftsmanship, CivicKind::StateWorkforce),
        (CivicKind::StateWorkforce, CivicKind::GamesAndRecreation),
    ] {
        let pool = [CivicKind::ForeignTrade, military, last];
        expected.push(pool[rng.draw_index(pool.len())]);
        w.complete_civic(me, done);
        assert_eq!(w.state().rng().gameplay, rng);
        assert_eq!(w.draw_gameplay(97), rng.below(97));
        assert!(
            w.state()
                .players()
                .get(me)
                .unwrap()
                .civic_queue()
                .eq(expected.iter().copied())
        );
    }
}

#[test]
fn exclusive_vote_consumes_the_old_tail_and_survives_restore() {
    let (sim, me) = minor();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_tech_queue(me, &[TechKind::Mining, TechKind::AnimalHusbandry]);
    w.set_research_ballot(
        me,
        ballot(
            &[(TechKind::Writing, 10), (TechKind::AnimalHusbandry, 1)],
            &[],
        ),
    );
    let mut s: c6_sim::state::GameState =
        bincode::deserialize(&bincode::serialize(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    let rng = w.state().rng().gameplay;
    w.complete_tech(me, TechKind::Writing);
    let p = w.state().players().get(me).unwrap();
    assert!(p.tech_queue().eq([TechKind::AnimalHusbandry]));
    assert_eq!(w.state().rng().gameplay, rng);
}
