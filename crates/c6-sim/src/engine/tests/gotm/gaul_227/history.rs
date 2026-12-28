//! Continue the T46 branch with supplied population and assignment changes.
//! Only Recorded History uses a reconstructed research ledger.
use super::*;
use crate::progression;
use c6_core::CityId;
use c6_rules::GovernorPromotion::Connoisseur;
use c6_state::income::TICK;

fn staff(w: &mut WorldMut<'_>, city: CityId, sites: &[u32]) {
    let jobs: Vec<_> = sites.iter().copied().map(PlotId::new).collect();
    for &site in &jobs {
        let b = w.state().board();
        let center = w.state().cities().get(city).unwrap().plot;
        assert!(b.geometry().distance(center, site) <= 3);
        assert!(b.district(site).is_none());
        w.transfer_territory(city, site);
    }
    w.edit_city(city, |c| {
        c.population = jobs.len() as u16;
        c.worked_plots = jobs;
    });
}

pub(super) fn run(pair: &Value, s: &GameState, cities: [CityId; 3]) {
    let (r, i) = stock_rules();
    let mut trial = s.clone();
    let mut log = DeltaLog::new();
    let mut w = trial.world_mut(&mut log);
    let [capital, second, third] = cities;
    let mut cities = cities.to_vec();
    let records = &pair["cities"];
    let policy = r
        .policies
        .iter()
        .find(|p| p.key == "natural_philosophy")
        .unwrap();
    let history = policy.prereq_civic.unwrap();
    let drama = r
        .civics
        .iter()
        .find(|d| d.key == "drama_and_poetry")
        .unwrap()
        .kind;
    let iron = PlotId::new(3504);
    assert_eq!(w.state().board().resource(iron), Some(i.iron));
    assert_eq!(pair["end"]["plots"][3504]["im"], "IMPROVEMENT_MINE");
    w.set_world_era(Era::Classical);
    for (city, site, base) in [(capital, 3344, 3), (second, 3590, 2), (third, 2670, 4)] {
        let plot = PlotId::new(site);
        w.transfer_territory(city, plot);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), i.campus, plot).science,
            100 * base
        );
    }
    let mut sum = 0;
    for t in 47..=69usize {
        w.set_turn(t as u32);
        let turn = &pair["turns"][t - 1];
        let p = w.state().players().get(A).unwrap();
        assert_eq!(turn["techs"], p.techs.count());
        assert_eq!(turn["civics"], p.civics.count());
        assert_eq!(turn["cities"], cities.len());
        let mut batch = crate::modifiers::YieldBatch::new(r, w.state());
        let mut total = economy::IncomeQ8::default();
        for (n, &city) in cities.iter().enumerate() {
            let sample = report(pair, &records[n]);
            let c = w.state().cities().get(city).unwrap();
            assert_eq!(
                sample["Population"][t.to_string()],
                c.population,
                "T{t} city {n}"
            );
            let y = economy::opening_yields(&mut batch, city).income;
            for (key, v) in [
                ("Science", y.science),
                ("Culture", y.culture),
                ("Faith", y.faith),
            ] {
                assert_eq!(
                    sample[key][t.to_string()],
                    v / 256,
                    "T{t} city {n} {key}, {:?}",
                    c.worked_plots
                );
            }
            total += y;
        }
        for (key, v) in [
            ("SCIENCEPERTURN", total.science),
            ("CULTURE", total.culture),
            ("FAITHPERTURN", total.faith),
        ] {
            let entry = &pair["graphs"][key][t - 1];
            assert_eq!(entry[0], t);
            assert_eq!(entry[1].as_f64().unwrap() * 256., v as f64, "T{t} {key}");
        }

        // Player research precedes district completions. The second Campus
        // can thus boost the civic after its first regular credit.
        if (59..=65).contains(&t) {
            assert!(!progression::policy_available(p, Era::Classical, policy));
            sum += total.culture;
            let completed = progression::credit_culture_q8(r, &mut w, A, total.culture);
            assert_eq!(completed, (t == 65).then_some(history));
        }
        economy::allocate_luxuries(r, &mut w, A);
        match t {
            49 => {
                w.player_mut(A).unwrap().insert_tech(i.wheel);
            }
            50 => {
                let mut p = w.player_mut(A).unwrap();
                p.insert_civic(i.c_political_philosophy);
                p.set_government(i.classical_republic);
                p.active_policies_mut()
                    .extend([i.urban_planning, i.god_king]);
            }
            51 => {
                let mut p = w.player_mut(A).unwrap();
                p.insert_civic(i.c_mysticism);
                p.active_policies_mut().retain(|&k| k != i.god_king);
            }
            52 => staff(&mut w, second, &[3337, 3506, 3507]),
            54 => {
                districts::complete(&mut w, capital, &records[0], i.campus, 3344);
                let fourth = &records[3];
                assert_eq!(fourth["founded"], t);
                cities.push(crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    A,
                    UnitId::NONE,
                    PlotId::new(num(&fourth["plot"])),
                    String::new(),
                ));
            }
            55 => {
                staff(&mut w, capital, &[3342, 3426, 3511, 3512, 3596, 3594]);
                staff(&mut w, second, &[3421, 3506, 3507]);
            }
            56 => w.add_city_building(third, i.granary),
            58 => {
                staff(&mut w, third, &[3008, 2840, 2839]);
                w.player_mut(A).unwrap().insert_civic(drama);
                assert!(progression::can_research_civic(r, w.state(), A, history));
                // The earlier control trained a Slinger without selecting
                // a civic. Its seven Culture belongs to the supplied prior
                // advances, not the new ledger.
                let mut p = w.player_mut(A).unwrap();
                assert_eq!(p.culture_overflow_precise(), 7 * 256 * TICK);
                p.set_culture_overflow(0);
                p.set_current_civic(Some(history));
            }
            59 => {
                districts::complete(&mut w, second, &records[1], i.campus, 3590);
                let p = w.state().players().get(A).unwrap();
                assert!(p.civic_boosts.contains(history.index()));
                assert_eq!(
                    p.civic_progress_precise(history.index()),
                    (sum + 69 * 256) * TICK
                );
                staff(&mut w, cities[3], &[3179, 3012]);
                staff(&mut w, second, &[3337, 3506, 3507]);
            }
            61 => {
                w.player_mut(A).unwrap().insert_tech(i.masonry);
            }
            63 => {
                w.set_improvement(iron, i.mine);
                staff(&mut w, second, &[3504, 3506, 3507]);
            }
            64 => staff(&mut w, second, &[3337, 3421, 3507]),
            65 => {
                assert_eq!(
                    pair["graphs"]["GOVERNORTITLES"][2],
                    serde_json::json!([65, 1.0])
                );
                let p = w.state().players().get(A).unwrap();
                assert_eq!(p.culture_overflow_precise(), 577 * TICK);
                assert!(p.can_promote_governor(Connoisseur));
                assert!(progression::policy_available(p, Era::Classical, policy));
                w.promote_governor(A, Connoisseur);
                w.player_mut(A)
                    .unwrap()
                    .active_policies_mut()
                    .push(policy.kind);
                progression::grant_technology(r, &mut w, A, i.bronze_working);
                staff(&mut w, second, &[3504, 3421, 3507]);
            }
            66 => {
                districts::complete(&mut w, third, &records[2], i.campus, 2670);
                w.add_city_building(cities[3], i.monument);
                staff(&mut w, second, &[3504, 3421, 3507, 3591]);
                let mut p = w.player_mut(A).unwrap();
                p.insert_tech(i.currency);
                p.insert_civic(i.c_military_tradition);
            }
            68 => staff(&mut w, third, &[3008, 2840, 2839, 2925]),
            _ => {}
        }
        // Supply the effect of a third luxury for two reports. The source
        // of the Happy capital's temporary ten percent is unknown.
        if matches!(t, 66 | 67) {
            for &city in &cities {
                w.edit_city(city, |c| c.luxury_amenities += 1);
            }
        }
    }
}
