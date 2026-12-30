use super::*;
use crate::state::espionage::Spy;
use agendas::strength::start;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_french_opinion_bounds() {
    let (pair, mut s) = submitted_districts();
    let r = stock_rules().0;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, f] = [0, 2].map(PlayerId::new);
    let city = w
        .state()
        .players()
        .get(m)
        .unwrap()
        .cities
        .iter()
        .copied()
        .find(|&id| w.state().cities().get(id).unwrap().plot == PlotId::new(2708))
        .unwrap();
    // Submitted French opinion of Mali contains both BLACK_QUEEN (-8)
    // and LAST_VIKING_KING (+10). Only the random fleet can yield +10.
    w.player_mut(f).unwrap().set_leader(Some(Leader::Catherine));
    w.player_mut(f)
        .unwrap()
        .set_opening_agenda(Some(GreatWhiteFleet));
    assert!(!w.state().board().is_coastal_land(PlotId::new(2556)));
    let q = PlotId::new(2707);
    assert_eq!(pair["end"]["plots"][2707]["o"], 0);
    assert!(w.state().board().is_coastal_land(q));
    w.claim_plot_for_city(city, q);
    // Sensitivity only. Hold Mali at zero access and zero agents.
    // Five strictly stronger rivals are necessary and sufficient.
    w.set_turn(115);
    w.set_met(f, m);
    w.set_turn(243);
    w.player_mut(f).unwrap().set_naval_military_strength(50);
    let scores =
        |s: &GameState| [BlackQueen, Fleet].map(|kind| s.diplomacy().opinion(f, m, kind).value);
    for n in 1..=5 {
        let id = PlayerId::new(n);
        if id != f {
            w.edit_spies(id, |agents| agents.push(Some(Spy::default())));
        }
    }
    for (strength, expected) in [(0, -10), (40, 6), (60, 6), (61, 10)] {
        w.player_mut(m)
            .unwrap()
            .set_naval_military_strength(strength);
        start(r, &mut w, f);
        assert_eq!(scores(w.state()), [-8, expected]);
    }
    // One stronger rival leaves Mali second, two put it outside the bonus.
    for (id, expected) in [(3, 10), (4, 4)] {
        w.player_mut(PlayerId::new(id))
            .unwrap()
            .set_naval_military_strength(62);
        start(r, &mut w, f);
        assert_eq!(scores(w.state()), [-8, expected]);
    }
}

#[test]
fn coastal_and_espionage_comparisons_sample_on_separate_clocks() {
    let (r, i) = stock_rules();
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, f, h] = [0, 1, 2].map(PlayerId::new);
    found(&mut w, m, 65);
    w.player_mut(f).unwrap().set_leader(Some(Leader::Catherine));
    w.player_mut(h).unwrap().set_leader(Some(Leader::Harald));
    for id in [f, h] {
        w.set_met(id, m);
        w.player_mut(id).unwrap().set_naval_military_strength(50);
    }
    w.edit_spies(h, |agents| agents.push(Some(Spy::default())));
    w.edit_spies(m, |agents| {
        agents.push(Some(Spy {
            captured_by: Some(h),
            ..Default::default()
        }))
    });
    let scores = |s: &GameState| {
        [(f, BlackQueen), (f, Fleet), (h, LastVikingKing)]
            .map(|(id, k)| s.diplomacy().opinion(id, m, k).value)
    };
    w.set_turn(10);
    for id in [h, f] {
        start(r, &mut w, id);
    }
    assert_eq!(scores(w.state()), [0, 0, 0]);
    w.set_turn(11);
    for id in [h, f] {
        start(r, &mut w, id);
    }
    assert_eq!(scores(w.state()), [-8, 0, 0]);
    w.set_terrain(PlotId::new(66), Terrain::Coast, false);
    w.set_turn(12);
    start(r, &mut w, h);
    assert_eq!(scores(w.state()), [-8, 0, -13]);
    w.set_turn(31);
    w.player_mut(f)
        .unwrap()
        .set_pending_civic_agenda(Some(GreatWhiteFleet));
    crate::progression::grant_civic(r, &mut w, f, i.c_nationalism);
    assert_eq!(scores(w.state()), [-8, -10, -13]);
    w.edit_spies(m, |agents| agents[0].as_mut().unwrap().captured_by = None);
    w.player_mut(f).unwrap().set_naval_military_strength(0);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(32);
    start(r, &mut w, f);
    assert_eq!(scores(w.state()), [0, -10, -13]);
    w.set_terrain(PlotId::new(66), Terrain::Grassland, false);
    w.set_turn(33);
    start(r, &mut w, f);
    assert_eq!(scores(w.state()), [0, 0, -13]);
}

#[test]
fn black_queen_excludes_spies_in_transit_until_they_arrive() {
    use crate::state::espionage::{Assignment, Mission, Station};
    let r = stock_rules().0;
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, f, b] = [0, 1, 2].map(PlayerId::new);
    let city = found(&mut w, b, 65);
    w.player_mut(f).unwrap().set_leader(Some(Leader::Catherine));
    w.set_met(f, m);
    w.edit_spies(b, |a| a.push(Some(Spy::default())));
    w.edit_spies(m, |a| {
        a.push(Some(Spy {
            station: Some(Station {
                city,
                owner: b,
                assignment: Some(Assignment {
                    mission: Mission::Travel,
                    completes: 12,
                    siphon: 0,
                }),
            }),
            ..Default::default()
        }))
    });
    for (turn, expected) in [(11, -8), (12, 0)] {
        w.set_turn(turn);
        if turn == 12 {
            w.edit_spies(m, |a| {
                a[0].as_mut().unwrap().station.as_mut().unwrap().assignment = None
            });
        }
        start(r, &mut w, f);
        assert_eq!(
            w.state().diplomacy().opinion(f, m, BlackQueen).value,
            expected
        );
    }
}
