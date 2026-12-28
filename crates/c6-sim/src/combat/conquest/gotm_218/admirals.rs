//! The final admiral award and a controlled tie using the same commanders.
use super::*;
use crate::progression::ages::military::Victory;
use c6_rules::great_people::individuals;
use c6_state::{MomentKey, great_people::Past};

#[test]
fn gotm_218_jong_credits_nelson_with_an_earlier_admirals_aura() {
    let (r, ids) = stock_rules();
    let [himerios, magellan, nelson] = ["himerios", "ferdinand_magellan", "horatio_nelson"]
        .map(|key| individuals().find(|(_, d)| d.key == key).unwrap().0);
    let jong = r
        .units
        .iter()
        .find(|d| d.key == "indonesian_jong")
        .unwrap()
        .kind;
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let p = PlotId::new;
    // The submitted placements include Nelson on the ship's tile. For
    // the tie control put him one tile away and recycle an earlier slot.
    for tie in [false, true] {
        let mut state = world_for_pair();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for plot in [2628, 2629, 2712, 2713] {
            w.set_terrain(p(plot), Terrain::Coast, false);
        }
        let spare = world::spawn_unit(r, &mut w, a, ids.builder, p(2544), None);
        for (person, turn, plot) in [
            (himerios, 101, 2712),
            (magellan, 121, 2628),
            (nelson, 138, if tie { 2713 } else { 2629 }),
        ] {
            if tie && person == nelson {
                w.remove_unit(spare);
            }
            let unit = world::spawn_unit(r, &mut w, a, ids.great_admiral, p(plot), None);
            w.edit_great_people(|g| {
                g.past.push(Past {
                    person,
                    turn,
                    cost: 0,
                    recipient: Some((a, unit)),
                })
            });
        }
        let ship = world::spawn_unit(r, &mut w, a, jong, p(2629), None);
        let target = world::spawn_unit(r, &mut w, b, ids.warrior, p(2627), None);
        let credit = MomentKey::CommanderVictory;
        // Himerios already scored on 114, Magellan on 131. Leave the
        // latter available only in the tie control.
        w.remember_moment(a, credit(himerios));
        if !tie {
            w.remember_moment(a, credit(magellan));
        }
        let state = w.state();
        let victory = || {
            Victory::new(
                state.units().get(ship).unwrap(),
                state.units().get(target).unwrap(),
            )
        };
        let first = victory();
        let second = victory();
        let score = |s: &GameState| s.players().get(a).unwrap().ages.era_score;
        let before = score(w.state());
        first.record(r, &mut w, ship);
        assert_eq!(score(w.state()), before + 2);
        assert!(w.state().history().contains(&(a, credit(nelson))));
        second.record(r, &mut w, ship);
        assert_eq!(score(w.state()), before + if tie { 4 } else { 2 });
        assert!(w.state().history().contains(&(a, credit(magellan))));
    }
}
