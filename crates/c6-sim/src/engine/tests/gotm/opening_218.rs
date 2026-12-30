//! Dated village rewards and governor grants on the saved terrain. Orders, locks, visits
//! between sites and the order of unrelated random draws are unknown.
use super::*;
use crate::{SimRuntime, economy, progression, world};
use c6_core::StockRng;
use c6_core::{
    BuildingKind, CivicKind, GovernmentKind, ImprovementKind, PolicyKind, TechKind, UnitKind,
};
use c6_rules::Difficulty;
mod artemis;
mod dark;
mod diplomacy;
mod domestic;
mod people;

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the opening evidence from opening_218.py"]
fn gotm_218_opening_through_foreign_trade() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let rules = c6_rules::catalog::build_stock_rules_with_content(c6_rules::Content {
        monopolies: true,
        ..c6_rules::Content::INSTALLED
    });
    let r = &rules;
    let mut state = opening(&pair, Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_with_rules(r, &mut context);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    let capital = &pair["cities"][0];
    let history = report(&pair, capital);
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    assert_eq!(capital["founded"], 1);
    assert_eq!(capital["plot"], 3733);
    assert_eq!(
        pair["opening_events"],
        serde_json::json!([
            [12, 3400, "GOODY_MILITARY_GRANT_SCOUT"],
            [15, 4074, "GOODY_GOLD_SMALL_MODIFIER"]
        ])
    );
    assert_eq!(
        pair["opening_research"],
        serde_json::json!([
            [19, "TECH_IRRIGATION"],
            [25, "TECH_ANIMAL_HUSBANDRY"],
            [31, "CIVIC_FOREIGN_TRADE"]
        ])
    );
    for site in (0..w.state().board().plot_count() as u32).map(p) {
        if let Some(name) = pair["start"]["plots"][site.index()]["r"].as_str() {
            let def = r
                .resources
                .iter()
                .find(|k| k.key.eq_ignore_ascii_case(&name[9..]))
                .unwrap();
            w.set_resource(site, def.kind);
        }
    }
    for site in [3400, 4074] {
        assert_eq!(pair["start"]["plots"][site]["im"], "IMPROVEMENT_GOODY_HUT");
        w.place_village(p(site as u32));
    }
    w.set_turn(1);
    w.set_active_player(a);
    w.set_treasury_precise(a, 10 * 6400, 0);
    let mut player = w.player_mut(a).unwrap();
    player.set_human_difficulty(Some(Difficulty::Deity));
    player.set_current_tech(Some(TechKind::Pottery));
    player.set_current_civic(Some(CivicKind::CodeOfLaws));
    let city = crate::lifecycle::apply_found_city(&mut w, a, UnitId::NONE, p(3733), String::new());
    order(&mut w, city, ProductionItem::Unit(UnitKind::Scout));
    let mut scouts = Vec::new();
    let mut coastal_builder = None;
    let mut builder = None;
    let mut bologna = None;
    let mut second_city = None;
    let mut settler = None;
    for t in 2..=38usize {
        w.set_turn(t as u32);
        for (id, history) in std::iter::once((city, history))
            .chain(second_city.map(|id| (id, report(&pair, &pair["cities"][1]))))
        {
            let current = w.state().cities().get(id).unwrap();
            if id == city && (31..=32).contains(&t) {
                // The normal border preview selects Horses, and the
                // allocation drops Maize without a lock or purchase.
                assert_eq!(current.worked_plots.contains(&p(3734)), t == 31);
                assert_eq!(current.worked_plots.contains(&p(3565)), t == 32);
                if t == 31 {
                    assert_eq!(current.next_culture_plot, Some(p(3565)));
                }
            }
            dark::sample(r, w.state(), id, history, t);
        }
        let b = economy::treasury::budget(r, w.state(), a, |_, _| {});
        let player = w.state().players().get(a).unwrap();
        let row = &pair["turns"][t - 1];
        dark::score(r, w.state(), &pair, t);
        for (key, ticks) in [
            ("CULTURE", b.total.culture),
            ("SCIENCEPERTURN", b.total.science),
            ("FAITHPERTURN", b.total.faith),
            ("TOTALGOLD", player.gold_precise() / 25),
        ] {
            let sample = &pair["graphs"][key][t - 1];
            assert_eq!(sample[0], t);
            assert_eq!(
                sample[1].as_f64().unwrap() * 256.,
                ticks as f64,
                "T{t} {key}"
            );
        }
        crate::diplomacy::influence_income(&mut w, a);
        let tech = progression::credit_science_q8(&mut w, a, b.total.science);
        let civic = progression::credit_culture_q8(&mut w, a, b.total.culture);
        // Sailing is recorded on T34. The prior research split is unknown.
        if t < 34 {
            assert_eq!(
                tech,
                match t {
                    10 => Some(TechKind::Pottery),
                    19 => Some(TechKind::Irrigation),
                    25 => Some(TechKind::AnimalHusbandry),
                    _ => None,
                },
                "T{t}"
            );
        }
        assert_eq!(
            civic,
            match t {
                14 => Some(CivicKind::CodeOfLaws),
                31 => Some(CivicKind::ForeignTrade),
                _ => None,
            },
            "T{t}"
        );
        economy::treasury::settle_precise(&mut w, a, b.net_precise(), b.unit_disc, &mut Vec::new());
        let mut owner = w.player_mut(a).unwrap();
        owner.set_faith_precise(owner.faith_precise() + b.total.faith * 25);
        economy::allocate_luxuries(&mut w, a);
        let completed = economy::settle_city_activation(&mut w, city);
        assert_eq!(
            completed,
            match t {
                9 => Some(ProductionItem::Unit(UnitKind::Scout)),
                17 => Some(ProductionItem::Unit(UnitKind::Builder)),
                23 => Some(ProductionItem::Unit(UnitKind::Settler)),
                28 => Some(ProductionItem::Building(BuildingKind::Monument)),
                33 | 37 => Some(ProductionItem::Unit(UnitKind::Builder)),
                _ => None,
            },
            "T{t}"
        );
        if let Some(id) = second_city {
            economy::settle_city_activation(&mut w, id);
        }
        dark::capacity(&mut w, t);
        match t {
            37 => order(&mut w, city, ProductionItem::Unit(UnitKind::Trader)),
            33 => {
                order(&mut w, city, ProductionItem::Unit(UnitKind::Builder));
                builder = w.state().players().get(a).unwrap().units.last().copied();
            }
            28 => order(&mut w, city, ProductionItem::Unit(UnitKind::Builder)),
            34 => {
                progression::grant_technology(&mut w, a, TechKind::Sailing);
                let unit = builder.unwrap();
                w.move_unit(unit, p(3565));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, ImprovementKind::Pasture)
                    .unwrap();
                economy::apply_build_improvement(&mut w, unit, p(3565), ImprovementKind::Pasture);
            }
            35 => {
                w.player_mut(PlayerId::new(1))
                    .unwrap()
                    .insert_tech(TechKind::CelestialNavigation);
                progression::grant_technology(&mut w, a, TechKind::Mining);
            }
            38 => {
                let second = second_city.unwrap();
                let cost = economy::plot_purchase_cost(r, w.state(), a, second, p(3567)).unwrap();
                assert_eq!(cost, 9000);
                economy::purchase_plot(&mut w, second, p(3567), cost);
                economy::citizens::lock(&mut w, second, p(3567), 1);
                let boats = *w.state().players().get(a).unwrap().units.last().unwrap();
                coastal_builder = Some(boats);
                w.move_unit(boats, p(3816));
                let moves = crate::movement::max_movement(r, w.state(), boats);
                w.edit_unit(boats, |u| u.movement = moves);
                economy::can_build_improvement(
                    r,
                    w.state(),
                    a,
                    boats,
                    ImprovementKind::FishingBoats,
                )
                .unwrap();
                economy::apply_build_improvement(
                    &mut w,
                    boats,
                    p(3816),
                    ImprovementKind::FishingBoats,
                );
                economy::citizens::lock(&mut w, city, p(3816), 1);
                let unit = builder.unwrap();
                w.move_unit(unit, p(3568));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, ImprovementKind::Camp)
                    .unwrap();
                economy::apply_build_improvement(&mut w, unit, p(3568), ImprovementKind::Camp);
            }
            31 => w
                .player_mut(a)
                .unwrap()
                .set_current_civic(Some(CivicKind::EarlyEmpire)),
            5 => economy::citizens::lock(&mut w, city, p(3649), 1),
            8 => economy::citizens::lock(&mut w, city, p(3649), 0),
            9 | 18 => {
                // The observed debits allow these purchases without
                // identifying the plots. The camp yields 30 on Deity.
                if t == 9 {
                    scouts.push(*w.state().players().get(a).unwrap().units.last().unwrap());
                    order(&mut w, city, ProductionItem::Unit(UnitKind::Builder));
                } else {
                    let warrior = world::spawn_unit(&mut w, a, UnitKind::Warrior, p(3907), None);
                    w.place_camp(p(3907), 18);
                    assert!(world::activate_site(&mut w, p(3907), Some(warrior)));
                    let unit = builder.unwrap();
                    w.move_unit(unit, p(3732));
                    assert_eq!(
                        economy::can_build_improvement(
                            r,
                            w.state(),
                            a,
                            unit,
                            ImprovementKind::Farm
                        ),
                        Ok(p(3732))
                    );
                    economy::apply_build_improvement(&mut w, unit, p(3732), ImprovementKind::Farm);
                }
                let site = if t == 9 { p(3815) } else { p(3735) };
                let cost = economy::plot_purchase_cost(r, w.state(), a, city, site).unwrap();
                assert_eq!(cost, 5000);
                economy::purchase_plot(&mut w, city, site, cost);
            }
            10 => w
                .player_mut(a)
                .unwrap()
                .set_current_tech(Some(TechKind::Irrigation)),
            12 | 15 => {
                let (scout, site, seed) = if t == 12 {
                    (scouts[0], p(3400), 2)
                } else {
                    (scouts[1], p(4074), 1)
                };
                w.move_unit(scout, site);
                // Isolate the two recorded outcomes. These streams
                // do not reconstruct the game's synchronized RNG.
                *w.gameplay_rng() = StockRng::from_seed(seed);
                assert!(world::activate_site(&mut w, site, Some(scout)));
                assert_eq!(w.state().units().get(scout).unwrap().xp, 5);
                if t == 12 {
                    let second = *w.state().players().get(a).unwrap().units.last().unwrap();
                    let u = w.state().units().get(second).unwrap();
                    assert_eq!((u.kind, u.plot, u.xp), (UnitKind::Scout, p(3733), 0));
                    scouts.push(second);
                } else {
                    let belief = r.belief_by_collection_index(6).unwrap();
                    w.set_pantheon_founder(Some(a));
                    progression::religion::can_found_pantheon(r, w.state(), a, belief).unwrap();
                    progression::religion::apply_found_pantheon(&mut w, a, belief);
                    assert_eq!(w.state().players().get(a).unwrap().faith, 300);
                }
            }
            14 => {
                w.player_mut(a)
                    .unwrap()
                    .set_current_civic(Some(CivicKind::ForeignTrade));
                w.player_mut(a)
                    .unwrap()
                    .active_policies_mut()
                    .push(PolicyKind::UrbanPlanning);
                w.claim_pantheon(PlayerId::new(7), r.belief_by_collection_index(0).unwrap());
            }
            17 => {
                builder = w.state().players().get(a).unwrap().units.last().copied();
                economy::citizens::lock(&mut w, city, p(3734), 1);
                order(&mut w, city, ProductionItem::Unit(UnitKind::Settler));
            }
            19 => w
                .player_mut(a)
                .unwrap()
                .set_current_tech(Some(TechKind::AnimalHusbandry)),
            20 | 25 => {
                let unit = builder.unwrap();
                let (site, kind) = if t == 20 {
                    (p(3735), ImprovementKind::Plantation)
                } else {
                    (p(3564), ImprovementKind::Camp)
                };
                if t == 20 {
                    economy::citizens::lock(&mut w, city, p(3734), 0);
                }
                w.move_unit(unit, site);
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                assert_eq!(
                    economy::can_build_improvement(r, w.state(), a, unit, kind),
                    Ok(site)
                );
                economy::apply_build_improvement(&mut w, unit, site, kind);
            }
            24 => {
                w.remember_moment(PlayerId::new(4), crate::state::MomentKey::FirstShip);
            }
            23 => {
                settler = w.state().players().get(a).unwrap().units.last().copied();
                order(
                    &mut w,
                    city,
                    ProductionItem::Building(BuildingKind::Monument),
                );
            }
            26 => {
                assert_eq!(row["stats"]["NaturalWondersDiscovered"], 1);
                // The occurrence names the Causeway, but neither the witness
                // nor the order of reveals within its footprint is known.
                let mut found =
                    progression::ages::exploration::Discoveries::start(w.state(), a).unwrap();
                for q in [3409, 3492] {
                    assert_eq!(pair["start"]["plots"][q]["f"], "FEATURE_GIANTS_CAUSEWAY");
                    found.visit(
                        &w.state().players().get(a).unwrap().discovered,
                        w.state().board(),
                        q,
                        true,
                    );
                }
                found.finish(&mut w, a);
                assert!(
                    w.state()
                        .players()
                        .get(a)
                        .unwrap()
                        .tech_boosts
                        .contains(TechKind::Astrology.index())
                );
                let minor = w.add_player(Player::new(
                    PlayerId::NONE,
                    String::new(),
                    PlayerKind::CityState,
                    w.state().board().plot_count(),
                    r.techs.len(),
                    r.civics.len(),
                    r.units.len(),
                    r.resources.len(),
                    GovernmentKind::Chiefdom,
                ));
                w.player_mut(minor)
                    .unwrap()
                    .set_city_state(Some(c6_rules::CityState::Bologna));
                bologna = Some(minor);
                w.set_met(a, minor);
                crate::diplomacy::give_free_envoy(&mut w, a, minor);
            }
            27 => {
                let next = &pair["cities"][1];
                assert_eq!(next["founded"], t);
                let site = p(num(&next["plot"]));
                let unit = settler.unwrap();
                w.move_unit(unit, site);
                let id = crate::lifecycle::apply_found_city(&mut w, a, unit, site, String::new());
                second_city = Some(id);
                order(&mut w, id, ProductionItem::Building(BuildingKind::Monument));
                let deer = p(3568);
                let cost = economy::plot_purchase_cost(r, w.state(), a, id, deer).unwrap();
                assert_eq!(cost, 5500);
                economy::purchase_plot(&mut w, id, deer, cost);
            }
            _ => {}
        }
    }
    use crate::state::governors::GovernorEvent::TitlesGranted;
    use c6_rules::{
        GovernorKind::Pingala,
        GovernorPromotion::{Connoisseur, Researcher},
    };
    let grant = GameEvent::GovernorChanged {
        player: a,
        event: TitlesGranted(1),
    };
    let sources = pair["title_sources"].as_array().unwrap();
    assert_eq!(
        &sources[..3],
        serde_json::json!([
            [39, "CIVIC_EARLY_EMPIRE"],
            [50, "CIVIC_STATE_WORKFORCE"],
            [56, "DISTRICT_GOVERNMENT"]
        ])
        .as_array()
        .unwrap()
    );
    assert_eq!(
        pair["opening_policies"],
        serde_json::json!([[39, "POLICY_COLONIZATION"], [39, "POLICY_DISCIPLINE"]])
    );
    dark::evidence(&pair);
    let mut events = Vec::new();
    let second = second_city.unwrap();
    let mut towns = vec![city, second];
    let bologna = bologna.unwrap();
    use c6_rules::{Era, GreatPersonClass::Admiral};
    use progression::{government, great_people};
    // With no offer, unused Admiral earnings would be counted as Faith.
    // Keep the recorded sequence active without simulating rival recruitment.
    let offer = |key: &str| crate::state::great_people::Offer {
        person: c6_rules::great_people::individuals()
            .find(|(_, d)| d.key == key)
            .unwrap()
            .0,
        cost: 60,
        claimant: None,
        passed: Default::default(),
    };
    w.edit_great_people(|g| g.current[Admiral as usize] = Some(offer("artemisia")));
    let mut trader = None;
    for t in 39..=78usize {
        w.set_turn(t as u32);
        for (n, &id) in towns.iter().enumerate() {
            let history = report(&pair, &pair["cities"][n]);
            if n == 1 && t == 71 {
                // A production completion opens the specialist slot before
                // the city's assignment pass. The save shows the shift later.
                let c = w.state().cities().get(id).unwrap();
                assert_eq!(history["Population"]["71"], c.population);
                assert_eq!(history["BuildingsConstructed"]["71"], c.buildings.count());
                assert_eq!(history["DistrictsConstructed"]["71"], c.districts.len());
                assert!(c.worked_plots.contains(&p(3570)));
                assert_eq!(
                    economy::city_output_whole(r, w.state(), id),
                    [17, 10, 6, 3, 3, 2]
                );
                assert_eq!(history["Food"]["71"], 18);
                assert_eq!(history["Gold"]["71"], 4);
                continue;
            }
            if t <= [74, 72, 71, 72][n] {
                dark::sample(r, w.state(), id, history, t);
                continue;
            }
            if n == 1 && t <= 75 {
                dark::seventh(r, w.state(), id, history, t);
                continue;
            }
            w.edit_city(id, |c| {
                c.population = num(&history["Population"][t.to_string()]) as u16
            });
        }
        if t <= 64 {
            dark::score(r, w.state(), &pair, t);
        }
        if t == 47 {
            assert!(progression::ages::advance(&mut w, Era::Classical).contains(&(a, Age::Dark)));
            w.edit_age(a, |age| {
                age.dedications.insert(Dedication::FreeInquiry as usize);
            });
        }
        if t <= 74 {
            economy::allocate_luxuries(&mut w, a);
            if (68..=74).contains(&t) {
                for (n, &id) in towns.iter().enumerate() {
                    let report = report(&pair, &pair["cities"][n]);
                    let [_, _, _, science, culture, faith] =
                        economy::city_output_whole(r, w.state(), id);
                    for (key, value) in
                        [("Science", science), ("Culture", culture), ("Faith", faith)]
                    {
                        assert_eq!(report[key][t.to_string()], value, "T{t} city {n} {key}");
                    }
                }
            }
            let b = economy::treasury::budget(r, w.state(), a, |_, _| {});
            for (key, ticks) in [
                ("CULTURE", b.total.culture),
                ("SCIENCEPERTURN", b.total.science),
                ("FAITHPERTURN", b.total.faith),
            ] {
                let sample = &pair["graphs"][key][t - 1];
                assert_eq!(sample[0], t);
                assert_eq!(
                    sample[1].as_f64().unwrap() * 256.,
                    ticks as f64,
                    "T{t} {key}"
                );
            }
            if t <= 63 {
                let player = w.state().players().get(a).unwrap();
                assert_eq!(
                    pair["graphs"]["TOTALGOLD"][t - 1][1].as_f64().unwrap() * 6400.,
                    player.gold_precise() as f64,
                    "T{t}"
                );
                let faith = player.faith_precise() + b.total.faith * 25;
                w.player_mut(a).unwrap().set_faith_precise(faith);
                economy::treasury::settle_precise(
                    &mut w,
                    a,
                    b.net_precise(),
                    b.unit_disc,
                    &mut Vec::new(),
                );
            }
            if t <= 57 {
                let civic = progression::credit_culture_q8(&mut w, a, b.total.culture);
                assert_eq!(
                    civic,
                    match t {
                        39 => Some(CivicKind::EarlyEmpire),
                        43 => Some(CivicKind::Craftsmanship),
                        50 => Some(CivicKind::StateWorkforce),
                        57 => Some(CivicKind::PoliticalPhilosophy),
                        _ => None,
                    },
                    "T{t}"
                );
            }
        }
        // Points are collected before city production. Isolate recurring
        // Admiral income from replacement draws and rival claims.
        if t >= 61 {
            great_people::accrue(&mut w, a, great_people::Settlement::Forecast);
            let points = w.state().players().get(a).unwrap().gp_points[Admiral as usize];
            if t == 77 || t == 78 {
                assert_eq!(points, if t == 77 { 5600 } else { 6400 });
            }
        }
        crate::diplomacy::influence_income(&mut w, a);
        w.advance_governors(a);
        if t == 48 {
            progression::grant_technology(&mut w, a, TechKind::CelestialNavigation);
            progression::activate_era(&mut w, a);
        }
        if t <= 68 {
            if t >= 67 {
                dark::growth(r, w.state(), &towns, t);
            }
            let trained = dark::activate(&mut w, &towns, t);
            if t == 40 {
                trader = trained;
            }
            if matches!(t, 46 | 52) {
                settler = trained;
            }
        }

        if (69..=74).contains(&t) {
            assert_eq!(economy::settle_city_activation(&mut w, city), None);
            let lighthouse = ProductionItem::Building(BuildingKind::Lighthouse);
            let before = w
                .state()
                .cities()
                .get(second)
                .unwrap()
                .active_order()
                .copied();
            assert_eq!(
                economy::settle_city_activation(&mut w, second),
                (t == 70).then_some(lighthouse),
                "T{t} {before:?}"
            );
            if t == 71 {
                domestic::check(r, w.state().clone(), &towns, trader.unwrap(), &pair);
                economy::complete_item(
                    &mut w,
                    city,
                    ProductionItem::Building(BuildingKind::WaterMill),
                );
            }
            if t == 74 {
                assert_eq!(
                    history["Population"]["75"],
                    w.state().cities().get(city).unwrap().population
                );
            }
        }
        if (69..=71).contains(&t) {
            for &id in &towns[2..] {
                assert_eq!(economy::settle_city_activation(&mut w, id), None);
            }
        }

        match t {
            40 => progression::grant_technology(&mut w, a, TechKind::Astrology),
            45 => {
                w.player_mut(PlayerId::new(1))
                    .unwrap()
                    .insert_civic(CivicKind::PoliticalPhilosophy);
                w.remember_moment(PlayerId::new(1), crate::state::MomentKey::GovernmentTier(1));
            }
            63 => progression::boosts::met(&mut w, a, PlayerId::new(5)),
            61 => progression::grant_technology(&mut w, a, TechKind::Archery),
            62 => progression::grant_civic(&mut w, a, CivicKind::MilitaryTradition),
            64 => {
                progression::grant_technology(&mut w, a, TechKind::Masonry);
                progression::grant_civic(&mut w, a, CivicKind::GamesAndRecreation);
            }
            65 => progression::grant_technology(&mut w, a, TechKind::Shipbuilding),
            67 => progression::grant_technology(&mut w, a, TechKind::Wheel),
            68 => progression::grant_technology(&mut w, a, TechKind::HorsebackRiding),
            69 => progression::grant_civic(&mut w, a, CivicKind::MilitaryTraining),
            _ => {}
        }
        match t {
            39 => {
                let boats = coastal_builder.unwrap();
                w.move_unit(boats, p(3901));
                let moves = crate::movement::max_movement(r, w.state(), boats);
                w.edit_unit(boats, |u| u.movement = moves);
                economy::can_build_improvement(
                    r,
                    w.state(),
                    a,
                    boats,
                    ImprovementKind::FishingBoats,
                )
                .unwrap();
                economy::apply_build_improvement(
                    &mut w,
                    boats,
                    p(3901),
                    ImprovementKind::FishingBoats,
                );
                let cards = [PolicyKind::Colonization, PolicyKind::Discipline];
                progression::government::validate_policies(r, w.state(), a, &cards).unwrap();
                let mut actor = w.player_mut(a).unwrap();
                actor.set_current_civic(Some(CivicKind::Craftsmanship));
                actor.active_policies_mut().clear();
                actor.active_policies_mut().extend(cards);
                assert!(actor.can_appoint_governor(Pingala));
                w.appoint_governor(a, Pingala);
                w.assign_governor(a, Pingala, city);
            }
            40 => {
                progression::boosts::met(&mut w, a, PlayerId::new(1));
                crate::diplomacy::give_free_envoy(&mut w, a, bologna);
                let unit = builder.unwrap();
                w.move_unit(unit, p(3654));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, ImprovementKind::Pasture)
                    .unwrap();
                economy::apply_build_improvement(&mut w, unit, p(3654), ImprovementKind::Pasture);
            }
            41 => {
                dark::route(&mut w, trader.unwrap(), city);
                let unit = coastal_builder.unwrap();
                w.move_unit(unit, p(3815));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, ImprovementKind::Farm)
                    .unwrap();
                economy::apply_build_improvement(&mut w, unit, p(3815), ImprovementKind::Farm);
            }
            42 => {
                economy::citizens::lock(&mut w, city, p(3816), 0);
            }
            43 => w
                .player_mut(a)
                .unwrap()
                .set_current_civic(Some(CivicKind::StateWorkforce)),
            48 => {
                dark::ship(&mut w, city);
                dark::pause(&mut w, city, dark::harbor(3817));
                dark::pause(&mut w, second, dark::harbor(3570));
            }
            50 => {
                w.player_mut(a)
                    .unwrap()
                    .set_current_civic(Some(CivicKind::PoliticalPhilosophy));
                assert!(
                    w.state()
                        .players()
                        .get(a)
                        .unwrap()
                        .can_promote_governor(Connoisseur)
                );
                w.promote_governor(a, Connoisseur);
                let site = p(num(&pair["cities"][2]["plot"]));
                assert_eq!(pair["cities"][2]["founded"], 50);
                assert_eq!(pair["start"]["plots"][site.index()]["r"], "RESOURCE_SILVER");
                let unit = settler.take().unwrap();
                w.move_unit(unit, site);
                towns.push(crate::lifecycle::apply_found_city(
                    &mut w,
                    a,
                    unit,
                    site,
                    String::new(),
                ));
                builder = Some(dark::reserve(&mut w, city, towns[2]));
                economy::allocate_luxuries(&mut w, a);
            }
            51 | 53 => dark::mine(&mut w, towns[2], builder.unwrap(), t),
            56 => {
                assert!(
                    w.state()
                        .players()
                        .get(a)
                        .unwrap()
                        .can_promote_governor(Researcher)
                );
                w.promote_governor(a, Researcher);
            }
            57 => {
                dark::buy(
                    &mut w,
                    towns[2],
                    ProductionItem::Building(BuildingKind::Monument),
                    24000,
                );
                government::can_adopt_government(r, w.state(), a, GovernmentKind::Autocracy)
                    .unwrap();
                government::adopt(&mut w, a, GovernmentKind::Autocracy);
                let card = r
                    .policies
                    .iter()
                    .find(|d| d.key == "charismatic_leader")
                    .unwrap()
                    .kind;
                // Re-enact this card on T62 and T64.
                // Urban Planning fills the wildcard as a control.
                let cards = [
                    PolicyKind::Discipline,
                    PolicyKind::Colonization,
                    card,
                    PolicyKind::UrbanPlanning,
                ];
                government::prepare(
                    r,
                    w.state(),
                    w.state().players().get(a).unwrap(),
                    government::Loadout::Auto(&cards),
                )
                .unwrap()
                .unwrap()
                .apply(&mut w, a);
            }
            58 => {
                // A temporary Cattle Pasture is one way to account for
                // the extra Production. It does not survive to T147.
                // The coastal Builder spent its third charge on Rice.
                w.set_improvement(p(3485), ImprovementKind::Pasture);
                economy::reassign_citizens(&mut w, second);
                let row = &pair["cities"][3];
                assert_eq!(row["founded"], 58);
                w.move_unit(settler.unwrap(), p(num(&row["plot"])));
                towns.push(crate::lifecycle::apply_found_city(
                    &mut w,
                    a,
                    settler.take().unwrap(),
                    p(num(&row["plot"])),
                    String::new(),
                ));
                let cost = economy::plot_purchase_cost(r, w.state(), a, towns[3], p(3321)).unwrap();
                assert_eq!(cost, 6500);
                economy::purchase_plot(&mut w, towns[3], p(3321), cost);
                order(&mut w, towns[3], dark::harbor(3403));
            }
            61 | 65 | 74 => {
                if t == 61 {
                    dark::buy(
                        &mut w,
                        towns[3],
                        ProductionItem::Building(BuildingKind::Granary),
                        26000,
                    );
                }
                dark::harbors(&mut w, &towns, t);
                if t == 61 {
                    order(
                        &mut w,
                        second,
                        ProductionItem::Building(BuildingKind::Lighthouse),
                    );
                }
            }
            62 | 72 => w.edit_great_people(|g| {
                g.current[Admiral as usize] = Some(offer(if t == 62 {
                    "themistocles"
                } else {
                    "gaius_duilius"
                }));
            }),
            75 => {
                assert_eq!(
                    sources[3],
                    serde_json::json!([75, "CIVIC_DEFENSIVE_TACTICS"])
                );
                progression::grant_civic(&mut w, a, CivicKind::DefensiveTactics);
            }
            64 => {
                economy::grant_building(&mut w, towns[3], BuildingKind::Monument);
            }
            66 => {
                let player = w.state().players().get(a).unwrap();
                assert_eq!((player.influence_points, player.envoys_available), (100, 1));
                crate::diplomacy::apply_send_envoy(&mut w, a, bologna);
                assert_eq!(w.state().suzerain(bologna), Some(a));
            }
            73 => {
                economy::complete_item(
                    &mut w,
                    city,
                    ProductionItem::Building(BuildingKind::Lighthouse),
                );
            }
            _ => {}
        }

        if t == 62 {
            let unit = builder.unwrap();
            let site = p(3647);
            w.move_unit(unit, site);
            let moves = crate::movement::max_movement(r, w.state(), unit);
            w.edit_unit(unit, |u| u.movement = moves);
            economy::can_build_improvement(r, w.state(), a, unit, ImprovementKind::Quarry).unwrap();
            economy::apply_build_improvement(&mut w, unit, site, ImprovementKind::Quarry);
            assert!(
                w.state()
                    .players()
                    .get(a)
                    .unwrap()
                    .tech_boosts
                    .contains(TechKind::Masonry.index())
            );
        }
        dark::capacity(&mut w, t);
        if matches!(t, 69 | 70 | 73) {
            dark::training(&mut w, city, second, t);
        }
        if t == 74 {
            assert_eq!(
                pair["return_route"],
                serde_json::json!([23, 74, 0, 2, 2, [3653, 3737, 3736, 3735, 3734, 3733]])
            );
            dark::route(&mut w, trader.unwrap(), city);
            let (_, route) = w.state().trade_routes().iter().next().unwrap();
            assert_eq!(route.path, [3653, 3737, 3736, 3735, 3734, 3733].map(p));
            assert_eq!(route.started_turn, 74);
        }
        if matches!(t, 62 | 64 | 69) {
            dark::cards(&mut w, t);
        }
        if t == 68 {
            // End the conditional Pasture control. The independent Artemis
            // check uses only the five surviving improvement references.
            w.set_improvement(p(3485), ImprovementKind::NONE);
            w.set_improvement(p(3484), ImprovementKind::Mine);
            economy::reassign_citizens(&mut w, second);
        }
        if t == 48 || t == 51 {
            dark::receipt(&mut w);
        }
        crate::diplomacy::award_favor(&mut w);
        economy::trade::settle_routes(&mut w, a);
        if (41..=70).contains(&t) {
            assert_eq!(
                w.state().trade_routes().iter().count(),
                usize::from(t < 70),
                "T{t}"
            );
        }
        if (65..=68).contains(&t) {
            artemis::step(&mut w, &pair, city, second, t);
        }
        events.clear();
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        assert_eq!(
            events.iter().filter(|e| **e == grant).count(),
            usize::from(matches!(t, 39 | 50 | 56 | 75))
        );
        dark::posts(&events, t, city, second);
        if t == 39 || t == 50 {
            let civic = if t == 39 {
                CivicKind::EarlyEmpire
            } else {
                CivicKind::StateWorkforce
            };
            assert!(
                events.windows(2).any(|e| e
                    == [
                        grant.clone(),
                        GameEvent::CivicCompleted { player: a, civic }
                    ]),
                "T{t} {events:?}"
            );
        }
    }
    dark::currency(r, w.state().clone(), &pair, towns[3]);
    // Exercise the other eight verified grant sources in isolation.
    // The subsequent spending and city histories are not replayed.
    for row in &sources[4..] {
        let t = num(&row[0]);
        w.set_turn(t);
        let name = row[1].as_str().unwrap();
        if let Some(key) = name.strip_prefix("CIVIC_") {
            let civic = r
                .civics
                .iter()
                .find(|c| c.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            progression::grant_civic(&mut w, a, civic);
        } else {
            let key = name.strip_prefix("BUILDING_").unwrap();
            let building = r
                .buildings
                .iter()
                .find(|b| b.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            economy::complete_item(&mut w, city, ProductionItem::Building(building));
        }
        events.clear();
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        assert_eq!(
            events.iter().filter(|e| **e == grant).count(),
            1,
            "T{t} {name}"
        );
    }
}
mod aquarium;
