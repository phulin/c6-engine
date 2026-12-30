//! GOTM 226, Maya seat 6. Reconstruct the district sites separately
//! from the T77 first-unique event. No band played here in the ledger.
use super::shows::{band, found};
use super::*;
use crate::WorldMut;
use crate::state::MomentKey;
use crate::{
    modifiers::{self, EvalContext},
    progression::concerts,
};
use c6_core::{BuildingKind, ImprovementKind, TechKind};
use c6_core::{CityId, DistrictKind, EntityId};
use c6_rules::{Channel, TargetKind};

mod agendas;
mod labs;
mod neighbors;

fn maya(w: &mut WorldMut<'_>, owner: PlayerId) -> DistrictKind {
    let r = stock_rules();
    let kind = r
        .leader(Some(Leader::LadySixSky))
        .unwrap()
        .district(DistrictKind::Campus);
    let mut player = w.player_mut(owner).unwrap();
    player.set_leader(Some(Leader::LadySixSky));
    player.unique_districts_mut().insert(kind.index());
    kind
}

#[test]
fn gotm_226_maya_capital_radius_and_local_growth() {
    let r = stock_rules();
    let owner = PlayerId::new(0);
    for (site, percent) in [(2, 10), (1, -15)] {
        let (mut s, capital) = synthetic_capital();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        maya(&mut w, owner);
        let new = found(&mut w, owner, site);
        let builders = w
            .state()
            .units()
            .iter()
            .filter(|(_, u)| u.kind == c6_core::UnitKind::Builder)
            .count();
        assert_eq!(builders, usize::from(site == 2));
        for (city, pct) in [(capital, 0), (new, percent)] {
            let y = modifiers::sum_yields(
                r,
                w.state(),
                TargetKind::City,
                Channel::LocalYieldPercent,
                &EvalContext::for_city(owner, city),
            );
            assert_eq!(
                [y.food, y.production, y.gold, y.science, y.culture, y.faith],
                [pct; 6]
            );
        }
        w.set_river(PlotId::new(site), Direction::East);
        assert_eq!(economy::city_housing(r, w.state(), new), 2);
        let luxury = r.resources.iter().find(|d| d.key == "coffee").unwrap().kind;
        let farm = PlotId::new(site + 1);
        w.set_resource(farm, luxury);
        w.set_resource(PlotId::new(site - 1), luxury);
        assert_eq!(economy::city_amenities(r, w.state(), new).luxuries, 2);
        let gold = |s: &GameState| economy::plot_yields(r, s, farm, Some(owner)).gold;
        let base = gold(w.state());
        w.set_improvement(farm, ImprovementKind::Farm);
        assert_eq!(gold(w.state()), base + 100);
        assert_eq!(economy::city_housing(r, w.state(), new), 3);
        w.set_improvement(PlotId::new(site - 1), ImprovementKind::Farm);
        assert_eq!(economy::city_housing(r, w.state(), new), 5);
        w.set_improvement_pillaged(farm, true);
        assert_eq!(economy::city_housing(r, w.state(), new), 3);
        assert_eq!(gold(w.state()), base);
    }
}

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_maya_observatories() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [mali, owner] = [0, 6].map(PlayerId::new);
    let kind = maya(&mut w, owner);
    let def = r.district(kind);
    assert_eq!(
        (
            def.collection_index,
            def.replaces,
            def.cost,
            def.maintenance
        ),
        (30, Some(DistrictKind::Campus), 27, 1)
    );
    let grants = ProductionItem::Project(
        r.projects
            .iter()
            .find(|p| p.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    let space = r
        .promotions
        .iter()
        .find(|p| p.key == "space_rock")
        .unwrap()
        .kind;
    let capital = found(&mut w, owner, 3115);
    let second = found(&mut w, owner, 3450);
    let plot = PlotId::new(3365);
    w.transfer_territory(second, plot);
    let district = ProductionItem::District { kind, plot };
    assert!(economy::can_produce(r, w.state(), second, district).is_err());
    {
        let mut p = w.player_mut(owner).unwrap();
        p.set_computer_difficulty(Some(Difficulty::Deity));
        for tech in [
            TechKind::Writing,
            TechKind::Mining,
            r.building(BuildingKind::University).prereq_tech.unwrap(),
            TechKind::Chemistry,
        ] {
            p.insert_tech(tech);
        }
    }
    assert!(
        economy::can_produce(
            r,
            w.state(),
            second,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot
            }
        )
        .is_err()
    );
    // Stage two farms and hold net amenities at -1. The completion
    // and population are dated, the source of the Science jump is not.
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 3450)
        .unwrap();
    w.set_turn(77);
    w.edit_city(second, |c| {
        c.population = num(&row["Population"]["77"]) as u16;
        c.luxury_amenities = 5;
    });
    for n in [3366, 3449] {
        let q = PlotId::new(n);
        w.transfer_territory(second, q);
        w.set_improvement(q, ImprovementKind::Farm);
    }
    economy::can_produce(r, w.state(), second, district).unwrap();
    assert_eq!(
        economy::city_output_whole(r, w.state(), second)[3],
        num(&row["Science"]["77"]) as i32
    );
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let before = score(w.state());
    complete(&mut w, second, district);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueDistrict(kind)))
    );
    assert_eq!(
        economy::city_output_whole(r, w.state(), second)[3],
        num(&row["Science"]["78"]) as i32
    );
    w.set_turn(243);
    w.set_met(mali, owner);
    w.set_open_borders(owner, mali, true);
    let third = found(&mut w, owner, 2780);
    let fifth = found(&mut w, owner, 2615);
    let sixth = found(&mut w, owner, 2361);
    let eighth = found(&mut w, owner, 2521);
    let tenth = found(&mut w, owner, 2450);
    // Only districts that affect the pair counts. 2528 is an internal
    // Wonder district and Spaceport 2698 is unfinished.
    for (city, n, k) in [
        (sixth, 2444, DistrictKind::TheaterSquare),
        (third, 2612, DistrictKind::EntertainmentComplex),
        (third, 2863, DistrictKind::Encampment),
        (third, 2864, DistrictKind::IndustrialZone),
    ] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(&mut w, city, ProductionItem::District { kind: k, plot });
    }
    for (city, n, science) in [
        (second, 3365, 1),
        (sixth, 2529, 4),
        (fifth, 2614, 1),
        (third, 2867, 4),
        (capital, 2947, 5),
        (eighth, 2353, 7),
        (tenth, 2536, 0),
    ] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        for q in w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let entry = &pair["end"]["plots"][q.index()];
            let imp = match entry["im"].as_str() {
                Some("IMPROVEMENT_FARM") => ImprovementKind::Farm,
                Some("IMPROVEMENT_PLANTATION") => ImprovementKind::Plantation,
                _ => continue,
            };
            assert_eq!(entry["p"], false);
            if w.state().board().owner(q).is_none() {
                w.transfer_territory(city, q);
            }
            w.set_improvement(q, imp);
        }
        let item = ProductionItem::District { kind, plot };
        if n == 2536 {
            order(&mut w, city, item);
        } else if n != 3365 {
            complete(&mut w, city, item);
        }
        let id = w.state().board().district(plot).unwrap();
        assert_eq!(
            economy::district_output(r, w.state(), id).unwrap().science,
            100 * science,
            "plot {n}"
        );
        let unit = band(&mut w, plot, "Political Hippos", 4, 750);
        assert!(concerts::prepare(r, w.state(), mali, unit).is_none());
        if n != 2536 {
            economy::can_produce(r, w.state(), city, grants).unwrap();
            for k in [
                BuildingKind::Library,
                BuildingKind::University,
                BuildingKind::ResearchLab,
            ] {
                let item = ProductionItem::Building(k);
                economy::can_produce(r, w.state(), city, item).unwrap();
                complete(&mut w, city, item);
                assert!(
                    w.state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .building_plots
                        .contains(&(k, plot))
                );
            }
            let q = concerts::prepare(r, w.state(), mali, unit).unwrap();
            assert_eq!((q.base_tourism, q.effective_level), (500, 4));
        } else {
            assert!(economy::can_produce(r, w.state(), city, grants).is_err());
            assert!(
                economy::can_produce(
                    r,
                    w.state(),
                    city,
                    ProductionItem::Building(BuildingKind::Library)
                )
                .is_err()
            );
        }
        w.edit_unit(unit, |u| {
            u.promotions.insert(space.index());
        });
        let q = concerts::prepare(r, w.state(), mali, unit);
        if n == 2536 {
            assert!(q.is_none());
            continue;
        }
        let q = q.unwrap();
        assert_eq!((q.base_tourism, q.effective_level), (1000, 5));
        if n == 2353 {
            let plantation = PlotId::new(2354);
            w.set_improvement_pillaged(plantation, true);
            assert_eq!(
                economy::district_output(r, w.state(), id).unwrap().science,
                500
            );
        }
    }
    w.set_improvement_pillaged(PlotId::new(2354), false);
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "rationalism")
        .unwrap()
        .kind;
    w.player_mut(owner)
        .unwrap()
        .active_policies_mut()
        .push(card);
    economy::building_policies::attach(&mut w, owner, card);
    // City building modifiers from 785829. Isolate the percentage
    // before power, specialist choices, and city-wide multipliers.
    for (city, site, pop, percent) in [
        (capital, 2947, 14, 50),
        (second, 3365, 22, 50),
        (third, 2867, 16, 100),
        (fifth, 2614, 13, 0),
        (sixth, 2529, 9, 50),
        (eighth, 2353, 10, 50),
    ] {
        w.edit_city(city, |c| c.population = pop);
        let mut ctx = EvalContext::for_city(owner, city);
        ctx.plot.id = Some(PlotId::new(site));
        assert_eq!(
            modifiers::sum_i32(
                r,
                w.state(),
                TargetKind::City,
                Channel::BuildingYieldPercent,
                &ctx
            ),
            percent,
            "{site}"
        );
    }
    labs::check(
        &pair,
        w.state().clone(),
        owner,
        [capital, second, third, fifth, sixth, eighth],
    );
    // Supplied loss, not a recorded action. Raw adjacency drops
    // immediately but the high-adjacency requirement remains attached.
    let plantation = PlotId::new(2950);
    w.set_improvement_pillaged(plantation, true);
    let site = PlotId::new(2867);
    let district = w.state().board().district(site).unwrap();
    assert_eq!(
        economy::district_output(r, w.state(), district)
            .unwrap()
            .science,
        200
    );
    let tier = |s: &GameState| {
        let mut ctx = EvalContext::for_city(owner, third);
        ctx.plot.id = Some(site);
        modifiers::sum_i32(r, s, TargetKind::City, Channel::BuildingYieldPercent, &ctx)
    };
    assert_eq!(tier(w.state()), 100);
    w.edit_city(third, |c| c.population = 14);
    assert_eq!(tier(w.state()), 50);
    for (city, n, expected) in [(capital, 3030, 50), (third, 2866, 0)] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::CommercialHub,
                plot,
            },
        );
        assert_eq!(tier(w.state()), expected);
    }
    w.set_improvement_pillaged(plantation, false);
    assert_eq!(tier(w.state()), 0);
    let id = w.state().board().district(PlotId::new(2866)).unwrap();
    economy::district_loss::submerged(&mut w, id);
    assert_eq!(tier(w.state()), 50);
    let farm = PlotId::new(2613);
    assert_eq!(
        economy::improvement_adjacency(r, w.state(), farm, r.improvement(ImprovementKind::Farm))
            .production,
        200
    );
}

#[test]
fn local_luxury_amenities_do_not_change_distribution_priority() {
    let r = stock_rules();
    let owner = PlayerId::new(0);
    for adjacent in [true, false] {
        let (mut s, capital) = synthetic_capital();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        if adjacent {
            maya(&mut w, owner);
        }
        let others = [1, 8, 90, 99].map(|q| found(&mut w, owner, q));
        // Palace offsets two more required amenities. One local source
        // breaks the tie only for happiness, never for allocation.
        w.edit_city(capital, |c| c.population = 6);
        let site = PlotId::new(56);
        w.set_resource(site, c6_core::ResourceKind::Silk);
        w.set_improvement(site, ImprovementKind::Plantation);
        if !adjacent {
            let bazaar = r
                .buildings
                .iter()
                .find(|b| b.key == "grand_bazaar")
                .unwrap()
                .kind;
            w.add_city_building(capital, bazaar);
        }
        for _ in 0..2 {
            economy::allocate_luxuries(&mut w, owner);
            let a = economy::city_amenities(r, w.state(), capital);
            assert_eq!((a.luxuries, a.buildings, a.net()), (2, 2, 1));
            assert_eq!(
                others.map(|id| w.state().cities().get(id).unwrap().luxury_amenities),
                [1, 1, 1, 0]
            );
        }
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_maya_luxury_distribution() {
    use crate::progression::government;
    use crate::state::diplomacy::{Deal, Terms};
    use crate::state::{PolicyPlacement, PolicyPosition};
    use c6_rules::{
        GovernorKind::*,
        GovernorPromotion::*,
        PolicySlotKind::{Diplomatic, Economic, Wildcard},
    };
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = PlayerId::new(6);
    maya(&mut w, owner);
    w.set_turn(243);
    let centers = [
        3115, 3450, 2780, 2944, 2615, 2361, 2525, 2521, 2186, 2450, 2021, 1849, 2870, 3455, 3207,
    ];
    let cities = centers.map(|q| {
        let city = found(&mut w, owner, q);
        let row = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["plot"] == q)
            .unwrap();
        w.edit_city(city, |c| {
            c.population = num(&row["Population"]["243"]) as u16
        });
        city
    });
    // Restore only districts and buildings affecting amenities or the
    // three governor bonuses. The two Dams and Water Park matter in ties.
    for (n, q, key) in [
        (0, 3198, "entertainment_complex"),
        (1, 3620, "dam"),
        (1, 3701, "government"),
        (2, 2612, "entertainment_complex"),
        (2, 2863, "encampment"),
        (7, 2437, "entertainment_complex"),
        (8, 2016, "water_entertainment_complex"),
        (9, 2534, "dam"),
    ] {
        let kind = r.districts.iter().find(|d| d.key == key).unwrap().kind;
        let plot = PlotId::new(q);
        w.transfer_territory(cities[n], plot);
        complete(&mut w, cities[n], ProductionItem::District { kind, plot });
    }
    for (n, key) in [(1, "gov_tall"), (2, "arena")] {
        w.add_city_building(
            cities[n],
            r.buildings.iter().find(|b| b.key == key).unwrap().kind,
        );
    }
    let temple = r
        .wonders
        .iter()
        .find(|d| d.key == "temple_artemis")
        .unwrap()
        .kind;
    w.transfer_territory(cities[1], PlotId::new(3367));
    w.complete_wonder(temple, cities[1], PlotId::new(3367));
    // The Governor records give the home postings, active titles and
    // time on site. Only three are established. Omit Amani abroad.
    w.player_mut(owner).unwrap().set_governor_titles(17);
    for (g, n) in [(Reyna, 2), (Liang, 5), (Magnus, 6)] {
        w.assign_governor(owner, g, cities[n]);
    }
    for _ in 0..4 {
        w.advance_governors(owner);
    }
    for (g, n) in [(Pingala, 1), (Victor, 7)] {
        w.assign_governor(owner, g, cities[n]);
    }
    w.advance_governors(owner);
    w.assign_governor(owner, Moksha, cities[0]);
    for title in [
        ForestryManagement,
        TaxCollector,
        RenewableEnergy,
        ZoningCommissioner,
        SurplusLogistics,
        Industrialist,
        Connoisseur,
        Researcher,
        DefenseLogistics,
        Embrasure,
        AirDefenseInitiative,
    ] {
        assert!(
            w.state()
                .players()
                .get(owner)
                .unwrap()
                .can_promote_governor(title)
        );
        w.promote_governor(owner, title);
    }
    let card = |key: &str| r.policies.iter().find(|p| p.key == key).unwrap();
    let [prestige, liberalism, music] =
        ["civil_prestige", "liberalism", "music_censorship"].map(card);
    let mut p = w.player_mut(owner).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "fascism")
            .unwrap()
            .kind,
    );
    for def in [prestige, liberalism, music] {
        p.insert_civic(def.prereq_civic.unwrap());
    }
    let slot = |policy, slot| PolicyPlacement {
        policy,
        position: PolicyPosition { slot, index: 0 },
    };
    // Isolate the three amenity cards. Supply a rebuild using the
    // submitted extra diplomatic slot. The order of edits is unknown.
    let mut cards = vec![
        slot(prestige.kind, Economic),
        slot(liberalism.kind, Wildcard),
    ];
    p.set_policy_slots(&cards);
    let housing = economy::city_housing(r, w.state(), cities[2]);
    assert_eq!(economy::city_amenities(r, w.state(), cities[2]).civics, 2);
    let layout = government::Layout::before(r, w.state(), owner);
    let potala = r
        .wonders
        .iter()
        .find(|d| d.key == "potala_palace")
        .unwrap()
        .kind;
    w.transfer_territory(cities[3], PlotId::new(2860));
    w.complete_wonder(potala, cities[3], PlotId::new(2860));
    layout.rebuild(&mut w);
    let p = w.state().players().get(owner).unwrap();
    assert_eq!(government::placements(r, w.state(), p), cards);
    assert_eq!(economy::city_housing(r, w.state(), cities[2]), housing - 2);
    cards.insert(1, slot(music.kind, Diplomatic));
    let mut p = w.player_mut(owner).unwrap();
    p.enact_policy(music.kind);
    p.set_policy_slots(&cards);
    assert!(p.has_policy_effects(music.kind));
    assert!(!p.has_policy_effects(prestige.kind) && !p.has_policy_effects(liberalism.kind));
    let plots = &pair["end"]["plots"];
    for (q, p) in plots.as_array().unwrap().iter().enumerate() {
        if let Some(key) = p["r"].as_str().and_then(|k| k.strip_prefix("RESOURCE_"))
            && let Some(res) = r.resources.iter().find(|d| {
                d.key.eq_ignore_ascii_case(key) && d.class == c6_rules::ResourceClass::Luxury
            })
        {
            w.set_resource(PlotId::new(q as u32), res.kind);
        }
    }
    // Farm, Ski Resort and resource improvement ownership in city slot order.
    let sites: [&[u32]; 12] = [
        &[3030, 3031, 3032, 3113, 3114, 3117, 3283, 3284, 3285],
        &[3281, 3366, 3447, 3449, 3452, 3532, 3533, 3535, 3536],
        &[2611, 2613, 2695, 2778, 2782, 2783, 2865, 2950, 2952],
        &[2691, 2776, 2859],
        &[2530, 2532, 2616, 2699, 2700, 2702, 2784],
        &[2107, 2274, 2276, 2277, 2443, 2445],
        &[2439, 2526],
        &[2352, 2354, 2436, 2518, 2519, 2522, 2605, 2687, 2689],
        &[2017, 2019, 2100, 2185, 2268, 2269, 2270, 2271],
        &[2282, 2283, 2366, 2619],
        &[2022],
        &[1932],
    ];
    for (city, sites) in cities.into_iter().zip(sites) {
        for &q in sites {
            let p = &plots[q as usize];
            assert_eq!(p["saved_owner"], 6);
            let key = p["im"]
                .as_str()
                .unwrap()
                .strip_prefix("IMPROVEMENT_")
                .unwrap();
            let imp = r
                .improvements
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            let plot = PlotId::new(q);
            w.transfer_territory(city, plot);
            w.set_improvement(plot, imp);
            if p["p"] == true {
                w.set_improvement_pillaged(plot, true);
            }
        }
    }
    let resource = |key: &str| r.resources.iter().find(|d| d.key == key).unwrap().kind;
    w.player_mut(owner)
        .unwrap()
        .free_luxuries_mut()
        .push((resource("toys"), 1));
    // Collapse saved import and export balances into one counterparty.
    let mut terms = Terms::default();
    for k in ["diamonds", "dyes", "sugar", "honey"] {
        terms.request.resources.push((resource(k), 1));
    }
    for k in ["coffee", "truffles"] {
        terms.give.resources.push((resource(k), 1));
    }
    w.add_deal(Deal {
        from: owner,
        to: PlayerId::new(0),
        active: true,
        expires: 244,
        terms,
    });
    economy::allocate_luxuries(&mut w, owner);
    let p = w.state().players().get(owner).unwrap();
    let expected = [
        ("cocoa", [1, 4, 8, 9]),
        ("coffee", [1, 4, 8, 9]),
        ("diamonds", [1, 4, 7, 8]),
        ("dyes", [1, 4, 7, 9]),
        ("sugar", [3, 1, 4, 7]),
        ("truffles", [3, 9, 8, 5]),
        ("wine", [3, 9, 8, 5]),
        ("toys", [1, 4, 7, 2]),
        ("honey", [6, 11, 13, 1]),
    ]
    .into_iter()
    .flat_map(|(key, ids)| ids.map(|n| (cities[n], resource(key))))
    .collect::<Vec<_>>();
    assert_eq!(p.luxury_allocations, expected);
    for (n, city) in cities.into_iter().enumerate() {
        let a = economy::city_amenities(r, w.state(), city);
        assert_eq!(
            a.improvements,
            [6, 4, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][n]
        );
        assert_eq!(a.governors, if matches!(n, 2 | 5 | 6) { 2 } else { 0 });
        assert_eq!(a.civics, -i32::from(matches!(n, 0 | 1 | 2 | 4 | 7 | 8 | 9)));
        assert_eq!(
            a.luxuries - i32::from(w.state().cities().get(city).unwrap().luxury_amenities),
            [2, 0, 0, 0, 2, 2, 1, 3, 0, 0, 2, 1, 0, 0, 0][n]
        );
        // Remove all farms while retaining ordinary half-housing sources.
        let before = economy::city_housing(r, w.state(), city);
        let mut halves = 0;
        for &q in sites.get(n).copied().unwrap_or_default() {
            let plot = PlotId::new(q);
            if w.state().board().improvement(plot) == Some(ImprovementKind::Farm) {
                w.set_improvement_pillaged(plot, true);
            } else if w
                .state()
                .board()
                .geometry()
                .distance(plot, PlotId::new(centers[n]))
                <= 3
            {
                let imp = w.state().board().improvement(plot).unwrap();
                halves += r.improvement(imp).housing_hundredths;
            }
        }
        let farms = [3, 5, 2, 0, 2, 0, 0, 4, 5, 2, 0, 0, 0, 0, 0][n];
        assert_eq!(
            before - economy::city_housing(r, w.state(), city),
            farms + (halves % 100 + 50 * farms) / 100,
            "{}",
            centers[n]
        );
    }
}

fn policy_cities() -> (GameState, CityId, PlayerId) {
    let r = stock_rules();
    let board = Board::new(10, 10, false, Terrain::Grassland);
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [owner, buyer] = [Leader::LadySixSky, Leader::Trajan].map(|leader| {
        let id = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        w.player_mut(id).unwrap().set_leader(Some(leader));
        id
    });
    let city = found(&mut w, owner, 55);
    found(&mut w, buyer, 11);
    (s, city, buyer)
}

#[test]
fn rationalism_reattaches_only_on_changed_slot() {
    use crate::state::{PolicyPlacement, PolicyPosition};
    use crate::{Command, ProgressionOrder, Simulator};
    use c6_rules::PolicySlotKind::{Economic, Wildcard};
    let r = stock_rules();
    let (mut s, city, _) = policy_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = PlayerId::new(0);
    w.set_active_player(owner);
    let kind = maya(&mut w, owner);
    let plot = PlotId::new(56);
    w.transfer_territory(city, plot);
    complete(&mut w, city, ProductionItem::District { kind, plot });
    w.add_city_building(city, BuildingKind::Library);
    for n in [57, 46] {
        w.transfer_territory(city, PlotId::new(n));
        w.set_improvement(PlotId::new(n), ImprovementKind::Plantation);
    }
    let card = r.policies.iter().find(|p| p.key == "rationalism").unwrap();
    let mut p = w.player_mut(owner).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "classical_republic")
            .unwrap()
            .kind,
    );
    p.insert_civic(card.prereq_civic.unwrap());
    let prestige = r
        .policies
        .iter()
        .find(|p| p.key == "civil_prestige")
        .unwrap();
    p.insert_civic(prestige.prereq_civic.unwrap());
    p.set_policy_unlocked_this_turn(true);
    let slot = |policy, slot, index| PolicyPlacement {
        policy,
        position: PolicyPosition { slot, index },
    };
    let set = |s, placements| {
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        sim.execute(
            owner,
            Command::Progression(ProgressionOrder::SetPolicySlots { placements }),
        )
        .unwrap();
        sim.snapshot()
    };
    let library = |s: &GameState| {
        economy::building_output(r, s, city, BuildingKind::Library)
            .unwrap()
            .science
    };
    let a = slot(card.kind, Economic, 0);
    let b = slot(prestige.kind, Economic, 1);
    let mut s = set(s, vec![a]);
    assert_eq!(library(&s), 300);
    let mut w = s.world_mut(&mut context);
    w.set_improvement_pillaged(PlotId::new(57), true);
    let s = set(s, vec![a, b]);
    assert_eq!(library(&s), 300);
    let s = set(s, vec![b, slot(card.kind, Wildcard, 0)]);
    assert_eq!(library(&s), 200);
}

#[test]
fn rationalism_transfer_tests_the_replacement_before_final_damage() {
    let r = stock_rules();
    for wonder_last in [false, true] {
        let (mut s, city, buyer) = policy_cities();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let owner = PlayerId::new(0);
        let kind = maya(&mut w, owner);
        let plot = PlotId::new(56);
        w.transfer_territory(city, plot);
        complete(&mut w, city, ProductionItem::District { kind, plot });
        let id = w.state().board().district(plot).unwrap();
        for n in [46, 47, 66, 67] {
            w.set_terrain(PlotId::new(n), Terrain::Mountain, false);
        }
        let card = r
            .policies
            .iter()
            .find(|p| p.key == "rationalism")
            .unwrap()
            .kind;
        for who in [buyer, owner] {
            w.player_mut(who).unwrap().active_policies_mut().push(card);
            economy::building_policies::attach(&mut w, who, card);
        }
        assert_eq!(
            w.state()
                .players()
                .get(owner)
                .unwrap()
                .policy_adjacency(city, card),
            Some(0)
        );
        w.edit_district(id, |d| d.pillaged = true);
        if wonder_last {
            let p = PlotId::new(54);
            w.transfer_territory(city, p);
            w.complete_wonder(c6_core::WonderKind::Oracle, city, p);
        }
        crate::lifecycle::ownership::transfer(&mut w, city, buyer, 100);
        assert_eq!(
            w.state()
                .players()
                .get(owner)
                .unwrap()
                .policy_adjacency(city, card),
            None
        );
        assert_eq!(
            w.state()
                .players()
                .get(buyer)
                .unwrap()
                .policy_adjacency(city, card),
            Some(if wonder_last { 0 } else { 4 })
        );
        // CopyBuildings erases the pre-damage grant. Restoring population
        // afterward can still add the independent population tier.
        let preview = |s: &GameState| {
            economy::building_output(r, s, city, BuildingKind::Library)
                .unwrap()
                .science
        };
        let neutral = |w: &mut WorldMut<'_>| {
            let net = economy::city_net_amenities(r, w.state(), city);
            w.edit_city(city, |c| c.luxury_amenities -= net as i16);
        };
        neutral(&mut w);
        assert_eq!(preview(w.state()), 200);
        w.edit_city(city, |c| c.population = 15);
        neutral(&mut w);
        assert_eq!(preview(w.state()), 300);
        w.player_mut(buyer).unwrap().set_policy_slots(&[]);
        assert_eq!(preview(w.state()), if wonder_last { 200 } else { 100 });
        w.player_mut(buyer)
            .unwrap()
            .active_policies_mut()
            .push(card);
        economy::building_policies::attach(&mut w, buyer, card);
        assert_eq!(preview(w.state()), if wonder_last { 300 } else { 200 });
    }
}
