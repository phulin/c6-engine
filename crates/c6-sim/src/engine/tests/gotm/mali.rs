//! GOTM 226. Run with C6_GOTM_JSON pointing at the 782811 / 785829 extraction.
use super::*;
use crate::{SimRuntime, economy};
use c6_rules::Difficulty;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_growth() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(pair["seat"]["leader"], "LEADER_MANSA_MUSA");
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    for (n, q) in pair["start"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if let Some(key) = q["r"].as_str() {
            let key = key.strip_prefix("RESOURCE_").unwrap();
            let k = r
                .resources
                .iter()
                .find(|k| k.key.eq_ignore_ascii_case(key))
                .unwrap_or_else(|| panic!("{key}"));
            w.set_resource(PlotId::new(n as u32), k.kind);
        }
    }

    // Controlled activations only. No builds, purchases, locks, policies,
    // pantheon, research, other players or deals. Compare summaries before
    // each activation, with the two observed settlements after activation.
    let mut cities = vec![];
    for turn in 2..=36 {
        w.set_turn(turn);
        if turn >= 3 {
            let index = (turn - 1) as usize;
            let row = &pair["turns"][index];
            assert_eq!(row["turn"], turn);
            let pops = cities
                .iter()
                .map(|&id| w.state().cities().get(id).unwrap().population)
                .collect::<Vec<_>>();
            assert_eq!(row["population"], serde_json::json!(pops), "T{turn}");
            let income =
                economy::treasury::income_with_production(r, i, w.state(), actor, |_, _, _, _| {});
            for (graph, rate) in [
                ("FAITHPERTURN", income.faith),
                ("CULTURE", income.culture),
                ("SCIENCEPERTURN", income.science),
            ] {
                // A second building first appears in the T35 summary.
                if turn >= 35 && graph == "CULTURE" {
                    continue;
                }
                let sample = &pair["graphs"][graph][index];
                assert_eq!(sample[0], turn);
                assert_eq!(
                    sample[1].as_f64().unwrap() * 256.,
                    rate as f64,
                    "T{turn} {graph}"
                );
            }
            // Internal control checks. The save has no per-turn worker log.
            let capital = cities[0];
            let c = w.state().cities().get(capital).unwrap();
            assert_eq!(economy::city_housing(r, w.state(), capital), 6);
            assert_eq!(
                economy::city_yields(r, w.state(), capital).food,
                600 + 100 * i32::from(c.population)
            );
            assert_eq!(
                c.food_stored,
                match turn {
                    3..=5 => (turn - 3) * 500,
                    6..=11 => (turn - 6) * 400,
                    12..=22 => (turn - 12) * 300,
                    _ => (turn - 23) * 200,
                } as i32
            );
            if matches!(turn, 10 | 21 | 23) {
                let mut worked = c.worked_plots.clone();
                worked.sort();
                let expected = match turn {
                    10 => vec![2975, 3061],
                    21 => vec![2891, 2975, 3061],
                    _ => vec![2891, 2975, 3060, 3061],
                };
                assert_eq!(
                    worked,
                    expected.into_iter().map(PlotId::new).collect::<Vec<_>>()
                );
            }
            if turn >= 13 {
                let id = cities[1];
                assert_eq!(economy::city_housing(r, w.state(), id), 5);
                assert_eq!(economy::city_yields(r, w.state(), id).food, 700);
            }
        }
        if turn == 36 {
            break;
        }
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            economy::settle_city_activation(r, &mut w, &rt, id);
        }
        if matches!(turn, 2 | 12) {
            let entry = &pair["cities"][cities.len()];
            assert_eq!(entry["founded"], turn);
            let site = PlotId::new(num(&entry["plot"]));
            let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None);
            cities.push(crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                actor,
                settler,
                site,
                String::new(),
            ));
            economy::reconcile_luxury_amenities(r, &mut w);
        }
    }
    // Separate end-map observation, evaluated at base mine technology.
    let mine = PlotId::new(2887);
    let q = &pair["end"]["plots"][2887];
    assert_eq!(q["im"], "IMPROVEMENT_MINE");
    assert_eq!(q["oc"], pair["cities"][1]["id"]);
    assert_eq!(w.state().board().city_owner(mine), Some(cities[1]));
    w.set_improvement(mine, i.mine);
    for viewer in [None, Some(actor), Some(PlayerId::new(1))] {
        let y = economy::plot_yields(r, w.state(), mine, viewer);
        assert_eq!((y.production, y.gold), (100, 400));
    }
}
