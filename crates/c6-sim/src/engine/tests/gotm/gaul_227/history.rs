//! Continue the T46 branch with supplied population and assignment changes.
//! Reconstruct the Recorded History ledger and carry Science through Construction.
use super::*;
use crate::progression;
use crate::state::income::TICK;
use c6_core::CityId;
use c6_core::{BuildingKind, CivicKind, DistrictKind, ImprovementKind, PolicyKind, TechKind};
use c6_rules::GovernorPromotion::Connoisseur;

mod science;
mod universities;

fn staff(w: &mut WorldMut<'_>, city: CityId, sites: &[u32]) {
    w.edit_city(city, |c| c.population = sites.len() as u16);
    assign(w, city, sites);
}

fn assign(w: &mut WorldMut<'_>, city: CityId, sites: &[u32]) {
    let jobs: Vec<_> = sites.iter().copied().map(PlotId::new).collect();
    for &site in &jobs {
        let b = w.state().board();
        let center = w.state().cities().get(city).unwrap().plot;
        assert!(b.geometry().distance(center, site) <= 3);
        assert!(b.district(site).is_none());
        w.transfer_territory(city, site);
    }
    w.edit_city(city, |c| {
        assert_eq!(c.population as usize, jobs.len());
        c.worked_plots = jobs;
    });
}

pub(super) fn run(pair: &Value, s: &GameState, cities: [CityId; 3]) {
    let r = stock_rules();
    let mut trial = s.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = trial.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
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
    assert_eq!(
        w.state().board().resource(iron),
        Some(c6_core::ResourceKind::Iron)
    );
    assert_eq!(pair["end"]["plots"][3504]["im"], "IMPROVEMENT_MINE");
    w.set_world_era(Era::Classical);
    for (city, site, base) in [(capital, 3344, 3), (second, 3590, 2), (third, 2670, 4)] {
        let plot = PlotId::new(site);
        w.transfer_territory(city, plot);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, plot).science,
            100 * base
        );
    }
    let campus = ProductionItem::District {
        kind: DistrictKind::Campus,
        plot: PlotId::new(3344),
    };
    order(&mut w, capital, campus);
    let mut sum = 0;
    // Compare the continuous Library/Mill carry to the independent
    // Gardens control without changing the latter's assignments.
    let mut extra_carry = 0;
    let gardens = ProductionItem::Wonder {
        kind: r
            .wonders
            .iter()
            .find(|d| d.key == "hanging_gardens")
            .unwrap()
            .kind,
        plot: PlotId::new(3255),
    };
    let leader = r.leader(Some(Leader::Ambiorix)).unwrap();
    let kind = leader.district(DistrictKind::IndustrialZone);
    let industrial = |site| ProductionItem::District {
        kind,
        plot: PlotId::new(site),
    };
    let plaza = ProductionItem::District {
        kind: DistrictKind::Government,
        plot: PlotId::new(3508),
    };
    let chamber = ProductionItem::Building(
        r.buildings
            .iter()
            .find(|b| b.key == "gov_tall")
            .unwrap()
            .kind,
    );
    // The T29 eruption at 3168 removed Stone before any later jobs.
    // Restore its footprint here without attempting the original RNG.
    volcanoes::restore_eruption(pair, &mut w);
    for t in 47..=97usize {
        w.set_turn(t as u32);
        if t > 68 {
            economy::trade::settle_routes(&mut w, A);
        }
        if t == 90 {
            w.set_world_era(Era::Medieval);
        }
        if (77..=89).contains(&t) {
            // Keep the growth ledger independent of the supplied jobs.
            let jobs = match t {
                77 | 78 => [3504, 3337, 3507, 3421, 3420],
                79 => [3504, 3507, 3591, 3253, 3336],
                80 => [3504, 3337, 3506, 3421, 3420],
                _ => [3504, 3506, 3507, 3253, 3336],
            };
            assign(&mut w, second, &jobs);
        }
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
            let opening = economy::opening_yields(&mut batch, city);
            if (89..=94).contains(&t) && city == capital {
                assert_eq!(
                    sample["DistrictsConstructed"][t.to_string()],
                    c.districts.len()
                );
            }
            if t >= 89 {
                assert_eq!(
                    sample["BuildingsConstructed"][t.to_string()],
                    c.buildings.iter_ones().count(),
                    "T{t} city {n}"
                );
            }
            if city == capital && t == 69 {
                // Reusing the assignments from T68 leaves a discrepancy
                // before either of the two supplied Mine builds.
                assert_eq!(
                    (opening.food_q8, opening.production_q8),
                    (16 * 256, 17 * 256)
                );
                assert_eq!(sample["Food"]["69"], 17);
                assert_eq!(sample["Production"]["69"], 15);
            }
            if city == second && t <= 76 || city == capital && t <= 68 {
                for (k, v) in [
                    ("Food", opening.yields.food),
                    ("Production", opening.yields.production),
                    ("Gold", opening.yields.gold),
                ] {
                    assert_eq!(sample[k][t.to_string()], v / 100, "T{t} city {n} {k}");
                }
            }
            if t == 92 && city == second {
                // DoTurnActivate would run AssignCitizens after the border
                // step even on a turn without annexation. Compare that pass
                // with retaining the T91 jobs through the next report.
                let mut probe = w.state().clone();
                economy::reassign_citizens(
                    &mut probe.world_with_rules(r, &mut crate::SimRuntime::setup()),
                    second,
                );
                assert_eq!(economy::city_output_whole(r, &probe, second)[1], 38);
                assert_eq!(sample["Production"]["92"], 31);
            }
            if t >= 77 && city == second {
                assert_eq!(
                    sample["DistrictsConstructed"][t.to_string()],
                    c.districts.len() + c.wonder_districts.len(),
                    "T{t}"
                );
                assert_eq!(
                    sample["WondersConstructed"][t.to_string()],
                    u32::from(t >= 87)
                );
                for (key, v) in [
                    ("Food", opening.yields.food),
                    ("Production", opening.yields.production),
                    ("Gold", opening.yields.gold),
                ] {
                    assert_eq!(sample[key][t.to_string()], v / 100, "T{t} {key}");
                }
            }
            let y = opening.income;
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
            let completed = progression::credit_culture_q8(&mut w, A, total.culture);
            assert_eq!(completed, (t == 65).then_some(history));
        }
        if t == 68 {
            science::start(pair, &mut w, second, capital);
        }
        if (68..=77).contains(&t) {
            science::settle(pair, &mut w, t, total.science);
        }
        if t <= 54 {
            let credit = economy::city_output_whole(r, w.state(), capital)[1] * 100;
            let done = economy::credit_production(&mut w, capital, credit);
            assert_eq!(done, (t == 54).then_some(campus));
        }
        if matches!(t, 78..=80 | 89..=94) {
            // Supply the capital's reported whole credits as a lower bound.
            let adjacent = |s: &GameState| {
                [3424, 3592].map(|site| {
                    economy::district_adjacency_yields(r, s, kind, PlotId::new(site)).production
                })
            };
            let before = (t == 90).then(|| adjacent(w.state()));
            let titles = w.state().players().get(A).unwrap().governor_titles;
            let credit = num(&report(pair, &records[0])["Production"][t.to_string()]) as i32 * 100;
            let built = economy::credit_production(&mut w, capital, credit);
            assert_eq!(
                built,
                match t {
                    80 => Some(industrial(3424)),
                    90 => Some(plaza),
                    94 => Some(chamber),
                    _ => None,
                },
                "T{t}"
            );
            if let Some(before) = before {
                // The named Plaza row applies across city boundaries, even
                // though Gaul excludes the ordinary district-pair row.
                assert_eq!(adjacent(w.state()), before.map(|n| n + 100));
            }
            assert_eq!(
                w.state().players().get(A).unwrap().governor_titles,
                titles + u8::from(matches!(t, 90 | 94))
            );
        }
        if (66..=75).contains(&t) {
            // Separate the supplied population changes from the production
            // ledger until the first surviving Food advice on T76.
            if t == 66 {
                w.edit_city(second, |c| {
                    c.production_overflow = 0;
                    c.overflow_fraction = 0;
                });
                order(
                    &mut w,
                    second,
                    ProductionItem::Building(BuildingKind::Library),
                );
            }
            if t == 73 {
                order(
                    &mut w,
                    second,
                    ProductionItem::Building(BuildingKind::WaterMill),
                );
            }
            let rate = economy::opening_yields(
                &mut crate::modifiers::YieldBatch::new(r, w.state()),
                second,
            )
            .production_q8;
            assert_eq!(rate % 256, 0);
            let credit = (rate / 256) as i32 * 100;
            let built = economy::credit_production(&mut w, second, credit);
            assert_eq!(
                built,
                (t == 72).then_some(ProductionItem::Building(BuildingKind::Library))
            );
        }
        if t == 76 {
            let c = w.state().cities().get(second).unwrap();
            assert_eq!(c.active_order().unwrap().progress, 7200);
            assert_eq!(
                economy::growth_forecast(r, w.state(), second)
                    .unwrap()
                    .change_q8,
                -256
            );
            // Keep the same supplied food account as the previous T77 branch.
            w.edit_city(second, |c| {
                c.food_stored = 900;
                c.food_fraction = 0;
            });
        }
        if (76..=92).contains(&t) {
            if t == 89 {
                let c = w.state().cities().get(second).unwrap();
                for plot in [PlotId::NONE, PlotId::new(3592)] {
                    let item = ProductionItem::District { kind, plot };
                    assert_eq!(
                        economy::city_production_cost_hundredths(r, w.state(), c, item),
                        7300
                    );
                    assert_eq!(economy::forecast_turns(r, w.state(), c, item, 0), Some(1));
                }
            }
            let opening = economy::opening_yields(
                &mut crate::modifiers::YieldBatch::new(r, w.state()),
                second,
            );
            if t == 85 {
                let mut branch = w.state().clone();
                let mut context = crate::SimRuntime::setup();
                let mut probe = branch.world_mut(&mut context);
                probe.edit_city(second, |c| c.queue[0].progress += extra_carry);
                assert_eq!(
                    economy::settle_opening(&mut probe, second, opening, crate::Activation::Live)
                        .unwrap()
                        .completed,
                    Some(gardens)
                );
                assert_eq!(report(pair, &records[1])["WondersConstructed"]["86"], 0);
            }
            w.runtime_mut().trace = Some(vec![]);
            let from = w.runtime().trace().len();
            let step =
                economy::settle_opening(&mut w, second, opening, crate::Activation::Live).unwrap();
            if (77..=84).contains(&t) {
                if let Some(added) = w.runtime().trace()[from..].iter().find_map(|e| match e {
                    crate::Observation::ProductionCredited { city, added, .. }
                        if *city == second =>
                    {
                        Some(*added)
                    }
                    _ => None,
                }) {
                    assert_eq!(
                        added,
                        opening.production_q8 * TICK + if t == 77 { 6 * 256 * TICK } else { 0 }
                    );
                } else {
                    panic!("missing Gardens credit");
                }
            }
            if t == 76 {
                let c = w.state().cities().get(second).unwrap();
                assert_eq!(
                    (step.food_change_q8, c.food_stored, c.production_overflow),
                    (0, 900, 1200)
                );
                assert_eq!(c.growth_notices.food_focus, Some(76));
                assert_eq!(pair["growth"]["3338"]["notices"][1], 76);
                assert!(pair["growth"]["3338"]["notices"][0].is_null());
                assert_eq!(c.growth_notices.starvation, None);
                let mut events = Vec::new();
                events.extend(w.runtime_mut().take_notices());
                assert!(events.contains(&crate::Notice::ResearchBoosted {
                    reward: c6_rules::boosts::Reward::Eureka(TechKind::Construction),
                    progress_before: 68
                }));
                assert_eq!(
                    w.state()
                        .players()
                        .get(A)
                        .unwrap()
                        .tech_progress_precise(TechKind::Construction.index()),
                    (4186 + total.science + 79 * 256) * TICK
                );
            }
            assert_eq!(
                step.completed,
                match t {
                    76 => Some(ProductionItem::Building(BuildingKind::WaterMill)),
                    86 => Some(gardens),
                    89 => Some(industrial(3592)),
                    92 => Some(ProductionItem::Building(BuildingKind::Granary)),
                    _ => None,
                },
                "T{t}"
            );
        }
        if t == 95 {
            chamber_posting(pair, w.state(), cities[3], third);
        }
        if t == 97 {
            universities::compare(pair, &mut w, &cities);
            break;
        }
        if t >= 77 {
            w.advance_governors(A);
        }
        economy::allocate_luxuries(&mut w, A);
        match t {
            49 => {
                w.player_mut(A)
                    .unwrap()
                    .techs
                    .insert(TechKind::Wheel.index());
            }
            50 => {
                let p = w.player_mut(A).unwrap();
                p.civics.insert(CivicKind::PoliticalPhilosophy.index());
                p.set_government(c6_core::GovernmentKind::ClassicalRepublic);
                p.active_policies_mut().clear();
                p.active_policies_mut()
                    .extend([PolicyKind::UrbanPlanning, PolicyKind::GodKing]);
            }
            51 => {
                let p = w.player_mut(A).unwrap();
                p.civics.insert(CivicKind::Mysticism.index());
                p.active_policies_mut()
                    .retain(|&k| k != PolicyKind::GodKing);
            }
            52 => staff(&mut w, second, &[3337, 3506, 3507]),
            54 => {
                let fourth = &records[3];
                assert_eq!(fourth["founded"], t);
                cities.push(crate::lifecycle::apply_found_city(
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
            56 => w.add_city_building(third, BuildingKind::Granary),
            58 => {
                staff(&mut w, third, &[3008, 2840, 2839]);
                w.player_mut(A).unwrap().civics.insert(drama.index());
                assert!(progression::can_research_civic(r, w.state(), A, history));
                // The opening supplied a Slinger and Gaesatae without selecting
                // a civic. Their 19 Culture belongs to the supplied prior
                // advances, not the new ledger.
                let p = w.player_mut(A).unwrap();
                assert_eq!(p.culture_overflow_precise(), 19 * 256 * TICK);
                p.set_culture_overflow(0);
                p.set_current_civic(Some(history));
            }
            59 => {
                districts::complete(&mut w, second, &records[1], DistrictKind::Campus, 3590);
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
                w.player_mut(A)
                    .unwrap()
                    .techs
                    .insert(TechKind::Sailing.index());
            }
            63 => {
                // The Iron site gives one Science too many on the next report.
                // Supply a different Plains hill Mine and three Pastures.
                for site in [3170, 3507, 3591, 3086] {
                    let kind = if site == 3086 {
                        ImprovementKind::Mine
                    } else {
                        ImprovementKind::Pasture
                    };
                    assert_eq!(
                        pair["end"]["plots"][site]["im"],
                        if site == 3086 {
                            "IMPROVEMENT_MINE"
                        } else {
                            "IMPROVEMENT_PASTURE"
                        }
                    );
                    w.transfer_territory(second, PlotId::new(site as u32));
                    w.set_improvement(PlotId::new(site as u32), kind);
                }
                w.set_improvement(iron, ImprovementKind::Mine);
                staff(&mut w, second, &[3504, 3506, 3507]);
                let trial = economy::city_output_whole(r, w.state(), second);
                assert_eq!(
                    trial[3],
                    num(&report(pair, &records[1])["Science"]["64"]) as i32 + 1
                );
                staff(&mut w, second, &[3086, 3506, 3507]);
            }
            64 => staff(&mut w, second, &[3170, 3591, 3507]),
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
                progression::grant_technology(&mut w, A, TechKind::HorsebackRiding);
                staff(&mut w, second, &[3504, 3591, 3507]);
            }
            66 => {
                districts::complete(&mut w, third, &records[2], DistrictKind::Campus, 2670);
                w.add_city_building(cities[3], BuildingKind::Monument);
                staff(&mut w, second, &[3504, 3170, 3507, 3591]);
                let p = w.player_mut(A).unwrap();
                p.techs.insert(TechKind::IronWorking.index());
                p.civics.insert(CivicKind::MilitaryTradition.index());
            }
            68 => {
                staff(&mut w, third, &[3008, 2840, 2839, 2925]);
                volcanoes::start_route(&mut w, second, capital);
            }
            69 | 70 => {
                // Both sites have Mines at submission. A pair beside the
                // Campus raises its adjacency even without a new building.
                let site = if t == 69 { 3260 } else { 3261 };
                assert_eq!(pair["end"]["plots"][site]["im"], "IMPROVEMENT_MINE");
                let plot = PlotId::new(site as u32);
                w.transfer_territory(capital, plot);
                let builder =
                    crate::world::spawn_unit(&mut w, A, c6_core::UnitKind::Builder, plot, None);
                economy::apply_build_improvement(&mut w, builder, plot, ImprovementKind::Mine);
                let base = economy::district_adjacency_yields(
                    r,
                    w.state(),
                    DistrictKind::Campus,
                    PlotId::new(3344),
                );
                if t == 69 {
                    assert_eq!(base.science, 300);
                    let p = w.player_mut(A).unwrap();
                    p.civics.insert(CivicKind::GamesAndRecreation.index());
                    staff(&mut w, capital, &[3342, 3426, 3511, 3512, 3260, 3594]);
                } else {
                    assert_eq!(base.science, 400);
                    staff(&mut w, capital, &[3342, 3426, 3511, 3512, 3260, 3261]);
                }
            }
            71 => {
                staff(&mut w, capital, &[3342, 3426, 3511, 3512, 3260, 3261, 3594]);
                staff(&mut w, second, &[3504, 3170, 3507, 3591, 3506]);
                staff(&mut w, cities[3], &[3179, 3012, 3011]);
            }
            73 => staff(&mut w, second, &[3504, 3086, 3507, 3591, 3506]),
            74 => {
                first_oppidum(pair, w.state(), &cities);
                w.add_city_building(capital, BuildingKind::Library);
                staff(&mut w, capital, &[3342, 3426, 3175, 3512, 3260, 3261, 3594]);
                staff(&mut w, cities[3], &[3179, 3014, 3097]);
            }
            75 => {
                assign(&mut w, second, &[3504, 3421, 3507, 3422, 3506]);
                w.add_city_building(third, BuildingKind::Library);
                w.set_improvement(PlotId::new(3425), ImprovementKind::Mine);
                staff(&mut w, capital, &[3342, 3426, 3175, 3425, 3260, 3261, 3594]);
            }
            76 => {
                assert_eq!(pair["graphs"]["GOVERNORS"][1], serde_json::json!([76, 1.0]));
                assert_eq!(pair["governors"][1]["name"], "BUILDER");
                assert_eq!(pair["governors"][1]["plot"], records[2]["plot"]);
                progression::grant_civic(&mut w, A, CivicKind::DefensiveTactics);
                assert!(
                    w.state()
                        .players()
                        .get(A)
                        .unwrap()
                        .can_appoint_governor(c6_rules::GovernorKind::Liang)
                );
                // Preserve the original fourth-city Chamber control. Only the
                // hire is dated. The closing posting is tested separately.
                w.assign_governor(A, c6_rules::GovernorKind::Liang, cities[3]);
                w.transfer_territory(second, PlotId::new(3255));
                assert_eq!(
                    pair["end"]["plots"][3255]["wonder_type"],
                    "BUILDING_HANGING_GARDENS"
                );
                // Preserve the earlier independent six-Production control.
                w.edit_city(second, |c| {
                    extra_carry = c.production_overflow - 600;
                    c.production_overflow = 600;
                });
                // The placement signal identifies the host and turn, independently
                // of the next district sample and the assumed Mill overflow.
                assert_eq!(
                    pair["gardens_start"],
                    serde_json::json!([w.state().turn(), records[1]["id"]])
                );
                actions::contact(&mut w, 0);
                order(&mut w, second, gardens);
                let ProductionItem::Wonder { kind, .. } = gardens else {
                    unreachable!()
                };
                assert!(matches!(w.state().intelligence().occurrences().last(),
                    Some(crate::state::intelligence::Occurrence::Incident(item))
                    if item.turn == w.state().turn() && item.subject == A &&
                    item.kind == crate::state::intelligence::Gossip::Wonder(second, kind)));
                w.set_improvement(PlotId::new(2923), ImprovementKind::Mine);
                staff(&mut w, third, &[3008, 2840, 2839, 2923]);
            }
            77 => {
                w.add_city_building(capital, BuildingKind::Granary);
                w.add_city_building(cities[3], BuildingKind::Granary);

                w.transfer_territory(capital, PlotId::new(3424));
                w.edit_city(capital, |c| {
                    c.production_overflow = 0;
                    c.overflow_fraction = 0;
                });
                order(&mut w, capital, industrial(3424));
                assign(&mut w, capital, &[3342, 3426, 3175, 3425, 3260, 3261, 3594]);
            }

            80 => {
                w.add_city_building(third, BuildingKind::Monument);
                staff(&mut w, cities[3], &[3179, 3014, 3097, 3012]);
            }
            85 => {
                w.set_feature(PlotId::new(3594), c6_rules::Feature::None);
                w.set_improvement(PlotId::new(3594), ImprovementKind::Mine);
            }
            86 => {
                staff(&mut w, third, &[3008, 2840, 2839, 2923, 2757]);
                w.transfer_territory(second, PlotId::new(3592));
                order(&mut w, second, industrial(3592));
            }
            87 => {
                let p = w.player_mut(A).unwrap();
                p.civics.insert(
                    r.civics
                        .iter()
                        .find(|d| d.key == "feudalism")
                        .unwrap()
                        .kind
                        .index(),
                );
                p.active_policies_mut()
                    .retain(|&k| k != PolicyKind::UrbanPlanning);
                staff(
                    &mut w,
                    capital,
                    &[3342, 3426, 3175, 3425, 3260, 3261, 3594, 3176],
                );
            }
            88 => {
                assert!(
                    records[0]["districts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|d| d["type"] == "DISTRICT_GOVERNMENT" && d["plot"] == 3508)
                );
                w.transfer_territory(capital, PlotId::new(3508));
                // Supply overflow from the intervening unobserved orders.
                w.edit_city(capital, |c| {
                    c.production_overflow = 2400;
                    c.overflow_fraction = 0;
                });
                order(&mut w, capital, plaza);
                assign(
                    &mut w,
                    capital,
                    &[3342, 3426, 3175, 3425, 3260, 3261, 3594, 3176],
                );
            }
            89 => {
                progression::grant_technology(&mut w, A, TechKind::Stirrups);
                order(
                    &mut w,
                    second,
                    ProductionItem::Building(BuildingKind::Granary),
                );
                assign(&mut w, second, &[3504, 3337, 3506, 3507, 3252, 3421]);
                staff(&mut w, cities[3], &[3179, 3014, 3097, 3012, 3011]);
                assign(
                    &mut w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3594, 3176],
                );
                economy::complete_item(
                    &mut w,
                    third,
                    ProductionItem::Building(BuildingKind::AncientWalls),
                );
                assign(&mut w, third, &[3008, 2840, 2839, 2923, 2757]);
                assert!(
                    !w.state()
                        .players()
                        .get(A)
                        .unwrap()
                        .tech_boosts
                        .contains(TechKind::Mathematics.index())
                );
            }
            90 => {
                assert_eq!(
                    pair["graphs"]["TOTALDISTRICTSBUILT"][5],
                    serde_json::json!([90, 1.0])
                );
                assert!(
                    w.state()
                        .players()
                        .get(A)
                        .unwrap()
                        .tech_boosts
                        .contains(TechKind::Mathematics.index())
                );
                progression::grant_technology(&mut w, A, TechKind::Mathematics);
                w.player_mut(A)
                    .unwrap()
                    .active_policies_mut()
                    .push(PolicyKind::UrbanPlanning);
                let science = minor(&mut w, CityState::Fez);
                w.add_envoys(A, science, 1);
                order(&mut w, capital, chamber);
                assign(&mut w, second, &[3504, 3337, 3506, 3507, 3253, 3420]);
                assign(
                    &mut w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3594, 3176],
                );
            }
            91 => {
                assert_eq!(pair["graphs"]["GOVERNORS"][2], serde_json::json!([91, 1.0]));

                w.assign_governor(A, c6_rules::GovernorKind::Moksha, second);
                progression::grant_technology(&mut w, A, TechKind::Engineering);
                w.player_mut(A)
                    .unwrap()
                    .civics
                    .insert(CivicKind::MilitaryTraining.index());
                let science = minor(&mut w, CityState::Bologna);
                w.add_envoys(A, science, 1);
                assert_eq!(pair["end"]["plots"][3176]["im"], "IMPROVEMENT_MINE");
                w.set_improvement(PlotId::new(3176), ImprovementKind::Mine);
            }
            92 => {
                progression::grant_technology(&mut w, A, TechKind::Machinery);
                assign(&mut w, second, &[3504, 3337, 3506, 3507, 3253, 3420]);
                assert_eq!(pair["end"]["plots"][3007]["im"], "IMPROVEMENT_MINE");
                w.set_improvement(PlotId::new(3007), ImprovementKind::Mine);
                assign(&mut w, third, &[3008, 2840, 3007, 2923, 2757]);
            }
            94 => {
                w.player_mut(A).unwrap().civics.insert(
                    r.civics
                        .iter()
                        .find(|c| c.key == "mercenaries")
                        .unwrap()
                        .kind
                        .index(),
                );
                w.player_mut(A)
                    .unwrap()
                    .active_policies_mut()
                    .retain(|&k| k != PolicyKind::UrbanPlanning);
                assign(
                    &mut w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3594, 3176],
                );
            }
            95 => {
                volcanoes::improve_iron(&mut w, second);
                assign(&mut w, second, &[3504, 3337, 3085, 3507, 3253, 3420]);
                assign(
                    &mut w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3594, 3175],
                );
            }
            96 => {
                assert_eq!(pair["governors"][3]["turn"], t);
                w.appoint_governor(A, c6_rules::GovernorKind::Magnus);
                assert_eq!(records[4]["founded"], t);
                cities.push(crate::lifecycle::apply_found_city(
                    &mut w,
                    A,
                    UnitId::NONE,
                    PlotId::new(num(&records[4]["plot"])),
                    String::new(),
                ));
            }
            _ => {}
        }
        // Additional luxury sources are absent from the archive.
        if matches!(t, 66 | 67 | 74..) {
            for &city in &cities {
                w.edit_city(city, |c| {
                    c.luxury_amenities += match t {
                        // With the original four cities unchanged both Q8
                        // differences require Ecstatic in the new city.
                        96 if city == cities[4] => 6,
                        91.. => 5,
                        89.. => 4,
                        78.. => 3,
                        74.. => 2,
                        _ => 1,
                    }
                });
            }
        }
    }
}

// Separate score comparison after the five intervening reports. Keep
// the existing moment history and compare increments, since actions
// outside these cities account for some of the earlier era score.
fn first_oppidum(pair: &Value, s: &GameState, cities: &[CityId]) {
    let r = stock_rules();
    let mut trial = s.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = trial.world_mut(&mut context);
    let leader = r.leader(Some(Leader::Ambiorix)).unwrap();

    let kind = leader.district(DistrictKind::IndustrialZone);
    let before = &pair["turns"][79];
    let after = &pair["turns"][80];
    assert_eq!(before["turn"], 80);
    assert_eq!(after["turn"], 81);
    assert_eq!(before["techs"], after["techs"]);
    assert_eq!(
        pair["graphs"]["TOTALDISTRICTSBUILT"][3],
        serde_json::json!([80, 1.0])
    );
    w.set_turn(80);
    let p = w.player_mut(A).unwrap();
    // No new tech is recorded with this completion. Supply prior
    // Apprenticeship, and other advances consistent with the counts.
    for tech in [
        TechKind::Apprenticeship,
        TechKind::Masonry,
        TechKind::Construction,
    ] {
        p.techs.insert(tech.index());
    }
    p.civics.insert(CivicKind::DefensiveTactics.index());
    for (city, building) in [
        (cities[0], BuildingKind::Library),
        (cities[0], BuildingKind::Granary),
        (cities[1], BuildingKind::WaterMill),
        (cities[2], BuildingKind::Library),
        (cities[3], BuildingKind::Granary),
    ] {
        w.add_city_building(city, building);
    }
    let score = |s: &GameState| crate::lifecycle::live_score(r, s, A);
    let start = score(w.state());
    assert_eq!(before["buildings"], start.buildings);
    assert_eq!(before["techs"], start.technologies);
    assert_eq!(before["civics"], start.civics);
    assert_eq!(start.specialty_districts, 3);
    // Either of the first two cities could have built the first Oppidum.
    for (n, site) in [(0, 3424), (1, 3592)] {
        let mut trial = w.state().clone();
        let mut events = crate::SimRuntime::setup();
        let mut branch = trial.world_mut(&mut events);
        let city = cities[n];
        let plot = PlotId::new(site);
        branch.transfer_territory(city, plot);
        let item = ProductionItem::District { kind, plot };
        economy::can_produce(r, branch.state(), city, item).unwrap();
        districts::complete(&mut branch, city, &pair["cities"][n], kind, site);
        let district = score(branch.state());
        assert_eq!(
            district.era_score - start.era_score,
            num(&after["era"]) - num(&before["era"])
        );
        assert_eq!(district.specialty_districts, 5);
        assert_eq!(district.technologies, start.technologies);
        assert!(
            branch
                .state()
                .history()
                .contains(&(A, crate::state::MomentKey::UniqueDistrict(kind)))
        );
        branch.add_city_building(cities[2], BuildingKind::Monument);
        branch.edit_city(cities[3], |c| c.population += 1);
        let end = score(branch.state());
        assert_eq!(after["buildings"], end.buildings);
        assert_eq!(
            end.total() - start.total(),
            (num(&after["score"]) - num(&before["score"])) as i32
        );
    }
}

// Isolate the effect of moving Liang after the T95 report. Hold all
// other orders and city yields fixed. This does not date any move.
fn chamber_posting(pair: &Value, state: &GameState, source: CityId, destination: CityId) {
    use c6_rules::GovernorKind::Liang;
    let r = stock_rules();
    let observed = report(pair, &pair["cities"][3]);
    let sample = |s: &GameState| {
        let mut batch = crate::modifiers::YieldBatch::new(r, s);
        let y = economy::opening_yields(&mut batch, source).income;
        (
            economy::city_net_amenities(r, s, source),
            y.science,
            y.culture,
        )
    };
    let (amenities, science, culture) = sample(state);
    assert_eq!(observed["Science"]["95"], science / 256);
    assert_eq!(observed["Culture"]["95"], culture / 256);
    let mut branch = state.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = branch.world_mut(&mut context);
    let target = |s: &GameState| economy::city_net_amenities(r, s, destination);
    let before = target(state);
    assert_eq!(
        w.state().cities().get(destination).unwrap().plot,
        PlotId::new(num(&pair["governors"][1]["plot"]))
    );
    w.assign_governor(A, Liang, destination);
    let (after, unposted_science, unposted_culture) = sample(w.state());
    assert_eq!(after, amenities - 2);
    assert_eq!(economy::amenity_modifiers(amenities).1, 20);
    assert_eq!(economy::amenity_modifiers(after).1, 10);
    assert_eq!(
        (science - unposted_science, culture - unposted_culture),
        (64, 90)
    );
    for tick in 1..=5 {
        w.advance_governors(A);
        assert_eq!(target(w.state()), before + if tick == 5 { 2 } else { 0 });
    }
}
