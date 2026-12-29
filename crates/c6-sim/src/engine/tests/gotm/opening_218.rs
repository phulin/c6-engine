//! Dated village rewards and governor grants on the saved terrain. Orders, locks, visits
//! between sites and the order of unrelated random draws are unknown.
use super::*;
use crate::{SimRuntime, economy, progression, world};
use c6_core::StockRng;
use c6_rules::Difficulty;
mod artemis;
mod dark;
mod diplomacy;

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the opening evidence from opening_218.py"]
fn gotm_218_opening_through_foreign_trade() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let (rules, i) = c6_rules::catalog::build_stock_rules_with_content(c6_rules::Content {
        monopolies: true,
        ..c6_rules::Content::INSTALLED
    });
    let r = &rules;
    let mut state = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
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
    player.set_current_tech(Some(i.pottery));
    player.set_current_civic(Some(i.c_code_of_laws));
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(3733), String::new());
    order(&mut w, city, ProductionItem::Unit(i.scout));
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
        let b = economy::treasury::budget(r, i, w.state(), a, |_, _| {});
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
        crate::diplomacy::influence_income(r, &mut w, a);
        let tech = progression::credit_science_q8(r, &mut w, a, b.total.science);
        let civic = progression::credit_culture_q8(r, &mut w, a, b.total.culture);
        // Sailing is recorded on T34. The prior research split is unknown.
        if t < 34 {
            assert_eq!(
                tech,
                match t {
                    10 => Some(i.pottery),
                    19 => Some(i.irrigation),
                    25 => Some(i.animal_husbandry),
                    _ => None,
                },
                "T{t}"
            );
        }
        assert_eq!(
            civic,
            match t {
                14 => Some(i.c_code_of_laws),
                31 => Some(i.c_foreign_trade),
                _ => None,
            },
            "T{t}"
        );
        economy::treasury::settle_precise(
            r,
            &mut w,
            a,
            b.net_precise(),
            b.unit_disc,
            &mut Vec::new(),
        );
        let mut owner = w.player_mut(a).unwrap();
        owner.set_faith_precise(owner.faith_precise() + b.total.faith * 25);
        economy::allocate_luxuries(r, &mut w, a);
        let rt = SimRuntime::rebuild(w.state());
        let completed = economy::settle_city_activation(r, &mut w, &rt, city);
        assert_eq!(
            completed,
            match t {
                9 => Some(ProductionItem::Unit(i.scout)),
                17 => Some(ProductionItem::Unit(i.builder)),
                23 => Some(ProductionItem::Unit(i.settler)),
                28 => Some(ProductionItem::Building(i.monument)),
                33 | 37 => Some(ProductionItem::Unit(i.builder)),
                _ => None,
            },
            "T{t}"
        );
        if let Some(id) = second_city {
            let rt = SimRuntime::rebuild(w.state());
            economy::settle_city_activation(r, &mut w, &rt, id);
        }
        match t {
            37 => order(&mut w, city, ProductionItem::Unit(i.trader)),
            33 => {
                order(&mut w, city, ProductionItem::Unit(i.builder));
                builder = w.state().players().get(a).unwrap().units.last().copied();
            }
            28 => order(&mut w, city, ProductionItem::Unit(i.builder)),
            34 => {
                progression::grant_technology(r, &mut w, a, i.sailing);
                let unit = builder.unwrap();
                w.move_unit(unit, p(3565));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, i.pasture).unwrap();
                economy::apply_build_improvement(r, i, &mut w, unit, p(3565), i.pasture);
            }
            35 => {
                w.player_mut(PlayerId::new(1))
                    .unwrap()
                    .insert_tech(i.celestial_navigation);
                progression::grant_technology(r, &mut w, a, i.mining);
            }
            38 => {
                let second = second_city.unwrap();
                let cost = economy::plot_purchase_cost(r, w.state(), a, second, p(3567)).unwrap();
                assert_eq!(cost, 9000);
                economy::purchase_plot(r, &mut w, second, p(3567), cost);
                economy::citizens::lock(r, &mut w, second, p(3567), 1);
                let boats = *w.state().players().get(a).unwrap().units.last().unwrap();
                coastal_builder = Some(boats);
                w.move_unit(boats, p(3816));
                let moves = crate::movement::max_movement(r, w.state(), boats);
                w.edit_unit(boats, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, boats, i.fishing_boats).unwrap();
                economy::apply_build_improvement(r, i, &mut w, boats, p(3816), i.fishing_boats);
                economy::citizens::lock(r, &mut w, city, p(3816), 1);
                let unit = builder.unwrap();
                w.move_unit(unit, p(3568));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, i.camp).unwrap();
                economy::apply_build_improvement(r, i, &mut w, unit, p(3568), i.camp);
            }
            31 => w
                .player_mut(a)
                .unwrap()
                .set_current_civic(Some(i.c_early_empire)),
            5 => economy::citizens::lock(r, &mut w, city, p(3649), 1),
            8 => economy::citizens::lock(r, &mut w, city, p(3649), 0),
            9 | 18 => {
                // The observed debits allow these purchases without
                // identifying the plots. The camp yields 30 on Deity.
                if t == 9 {
                    scouts.push(*w.state().players().get(a).unwrap().units.last().unwrap());
                    order(&mut w, city, ProductionItem::Unit(i.builder));
                } else {
                    let warrior = world::spawn_unit(r, &mut w, a, i.warrior, p(3907), None);
                    w.place_camp(p(3907), 18);
                    assert!(world::activate_site(r, &mut w, p(3907), Some(warrior)));
                    let unit = builder.unwrap();
                    w.move_unit(unit, p(3732));
                    assert_eq!(
                        economy::can_build_improvement(r, w.state(), a, unit, i.farm),
                        Ok(p(3732))
                    );
                    economy::apply_build_improvement(r, i, &mut w, unit, p(3732), i.farm);
                }
                let site = if t == 9 { p(3815) } else { p(3735) };
                let cost = economy::plot_purchase_cost(r, w.state(), a, city, site).unwrap();
                assert_eq!(cost, 5000);
                economy::purchase_plot(r, &mut w, city, site, cost);
            }
            10 => w
                .player_mut(a)
                .unwrap()
                .set_current_tech(Some(i.irrigation)),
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
                assert!(world::activate_site(r, &mut w, site, Some(scout)));
                assert_eq!(w.state().units().get(scout).unwrap().xp, 5);
                if t == 12 {
                    let second = *w.state().players().get(a).unwrap().units.last().unwrap();
                    let u = w.state().units().get(second).unwrap();
                    assert_eq!((u.kind, u.plot, u.xp), (i.scout, p(3733), 0));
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
                    .set_current_civic(Some(i.c_foreign_trade));
                w.player_mut(a)
                    .unwrap()
                    .active_policies_mut()
                    .push(i.urban_planning);
                w.claim_pantheon(PlayerId::new(7), r.belief_by_collection_index(0).unwrap());
            }
            17 => {
                builder = w.state().players().get(a).unwrap().units.last().copied();
                economy::citizens::lock(r, &mut w, city, p(3734), 1);
                order(&mut w, city, ProductionItem::Unit(i.settler));
            }
            19 => w
                .player_mut(a)
                .unwrap()
                .set_current_tech(Some(i.animal_husbandry)),
            20 | 25 => {
                let unit = builder.unwrap();
                let (site, kind) = if t == 20 {
                    (p(3735), i.plantation)
                } else {
                    (p(3564), i.camp)
                };
                if t == 20 {
                    economy::citizens::lock(r, &mut w, city, p(3734), 0);
                }
                w.move_unit(unit, site);
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                assert_eq!(
                    economy::can_build_improvement(r, w.state(), a, unit, kind),
                    Ok(site)
                );
                economy::apply_build_improvement(r, i, &mut w, unit, site, kind);
            }
            24 => {
                w.remember_moment(PlayerId::new(4), c6_state::MomentKey::FirstShip);
            }
            23 => {
                settler = w.state().players().get(a).unwrap().units.last().copied();
                order(&mut w, city, ProductionItem::Building(i.monument));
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
                found.finish(r, &mut w, a);
                assert!(
                    w.state()
                        .players()
                        .get(a)
                        .unwrap()
                        .tech_boosts
                        .contains(i.astrology.index())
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
                    i.chiefdom,
                ));
                w.player_mut(minor)
                    .unwrap()
                    .set_city_state(Some(c6_rules::CityState::Bologna));
                bologna = Some(minor);
                w.set_met(a, minor);
                crate::diplomacy::give_free_envoy(r, &mut w, a, minor);
            }
            27 => {
                let next = &pair["cities"][1];
                assert_eq!(next["founded"], t);
                let site = p(num(&next["plot"]));
                let unit = settler.unwrap();
                w.move_unit(unit, site);
                let id =
                    crate::lifecycle::apply_found_city(r, i, &mut w, a, unit, site, String::new());
                second_city = Some(id);
                order(&mut w, id, ProductionItem::Building(i.monument));
                let deer = p(3568);
                let cost = economy::plot_purchase_cost(r, w.state(), a, id, deer).unwrap();
                assert_eq!(cost, 5500);
                economy::purchase_plot(r, &mut w, id, deer, cost);
            }
            _ => {}
        }
    }
    use c6_rules::{
        GovernorKind::Pingala,
        GovernorPromotion::{Connoisseur, Researcher},
    };
    use c6_state::governors::GovernorEvent::TitlesGranted;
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
    // After T68 isolate the empire rates with recorded populations.
    let mut events = Vec::new();
    let second = second_city.unwrap();
    let mut towns = vec![city, second];
    let bologna = bologna.unwrap();
    use c6_rules::{Era, GreatPersonClass::Admiral};
    use progression::{government, great_people};
    assert_eq!(
        pair["harbors"],
        serde_json::json!([
            [61, 3570, "DISTRICT_HARBOR"],
            [65, 3817, "DISTRICT_HARBOR"],
            [70, 3570, "BUILDING_LIGHTHOUSE"],
            [73, 3817, "BUILDING_LIGHTHOUSE"],
            [74, 3403, "DISTRICT_HARBOR"],
            [74, 3741, "DISTRICT_HARBOR"]
        ])
    );
    // With no offer, unused Admiral earnings would be counted as Faith.
    // Keep the recorded sequence active without simulating rival recruitment.
    let offer = |key: &str| c6_state::great_people::Offer {
        person: c6_rules::great_people::individuals()
            .find(|(_, d)| d.key == key)
            .unwrap()
            .0,
        cost: 60,
        claimant: None,
        passed: Default::default(),
    };
    w.edit_great_people(|g| g.current[Admiral as usize] = Some(offer("artemisia")));
    assert_eq!(
        pair["early_deals"],
        serde_json::json!([[48, 1], [51, 1], [63, 5], [63, 5], [63, 1], [63, 1]])
    );
    let mut trader = None;
    for t in 39..=78usize {
        w.set_turn(t as u32);
        for (n, &id) in towns.iter().enumerate() {
            let history = report(&pair, &pair["cities"][n]);
            if t <= 68 || n == 2 && t <= 71 || n == 3 && t <= 72 {
                dark::sample(r, w.state(), id, history, t);
                continue;
            }
            if t == 69 {
                let c = w.state().cities().get(id).unwrap();
                if n == 0 {
                    // The control is one Food short. The recorded population
                    // is used only for the later rate and points comparisons.
                    assert_eq!((c.population, c.food_stored, c.food_fraction), (7, 7600, 0));
                    assert_eq!(history["Population"]["69"], 8);
                } else {
                    assert_eq!(history["Population"]["69"], c.population);
                }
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
            economy::allocate_luxuries(r, &mut w, a);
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
            let b = economy::treasury::budget(r, i, w.state(), a, |_, _| {});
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
                    r,
                    &mut w,
                    a,
                    b.net_precise(),
                    b.unit_disc,
                    &mut Vec::new(),
                );
            }
            if t <= 57 {
                let civic = progression::credit_culture_q8(r, &mut w, a, b.total.culture);
                assert_eq!(
                    civic,
                    match t {
                        39 => Some(i.c_early_empire),
                        43 => Some(i.c_craftsmanship),
                        50 => Some(i.c_state_workforce),
                        57 => Some(i.c_political_philosophy),
                        _ => None,
                    },
                    "T{t}"
                );
            }
        }
        // Points are collected before city production. Isolate recurring
        // Admiral income from replacement draws and rival claims.
        if t >= 61 {
            great_people::accrue(r, &mut w, a, great_people::Settlement::Forecast);
            let points = w.state().players().get(a).unwrap().gp_points[Admiral as usize];
            if t == 77 || t == 78 {
                assert_eq!(points, if t == 77 { 5600 } else { 6400 });
            }
        }
        crate::diplomacy::influence_income(r, &mut w, a);
        w.advance_governors(a);
        if t == 48 {
            progression::grant_technology(r, &mut w, a, i.celestial_navigation);
            progression::activate_era(r, &mut w, a);
        }
        if t <= 68 {
            if t >= 67 {
                dark::growth(r, w.state(), &towns, t);
            }
            let trained = dark::activate(r, i, &mut w, &towns, t);
            if t == 40 {
                trader = trained;
            }
            if matches!(t, 46 | 52) {
                settler = trained;
            }
        }

        if (69..=71).contains(&t) {
            let rt = SimRuntime::rebuild(w.state());
            for &id in &towns[2..] {
                assert_eq!(economy::settle_city_activation(r, &mut w, &rt, id), None);
            }
        }

        match t {
            40 => progression::grant_technology(r, &mut w, a, i.astrology),
            45 => {
                w.player_mut(PlayerId::new(1))
                    .unwrap()
                    .insert_civic(i.c_political_philosophy);
                w.remember_moment(PlayerId::new(1), c6_state::MomentKey::GovernmentTier(1));
            }
            63 => progression::boosts::met(r, &mut w, a, PlayerId::new(5)),
            61 => progression::grant_technology(r, &mut w, a, i.archery),
            62 => progression::grant_civic(r, &mut w, a, i.c_military_tradition),
            64 => {
                progression::grant_technology(r, &mut w, a, i.masonry);
                progression::grant_civic(r, &mut w, a, i.c_games_and_recreation);
            }
            65 => progression::grant_technology(r, &mut w, a, i.shipbuilding),
            67 => progression::grant_technology(r, &mut w, a, i.wheel),
            68 => progression::grant_technology(r, &mut w, a, i.horseback_riding),
            _ => {}
        }
        match t {
            39 => {
                let cards = [i.colonization, i.discipline];
                progression::government::validate_policies(r, w.state(), a, &cards).unwrap();
                let mut actor = w.player_mut(a).unwrap();
                actor.set_current_civic(Some(i.c_craftsmanship));
                actor.active_policies_mut().clear();
                actor.active_policies_mut().extend(cards);
                assert!(actor.can_appoint_governor(Pingala));
                w.appoint_governor(a, Pingala);
                w.assign_governor(a, Pingala, city);
            }
            40 => {
                progression::boosts::met(r, &mut w, a, PlayerId::new(1));
                crate::diplomacy::give_free_envoy(r, &mut w, a, bologna);
                let unit = builder.unwrap();
                w.move_unit(unit, p(3654));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, i.pasture).unwrap();
                economy::apply_build_improvement(r, i, &mut w, unit, p(3654), i.pasture);
            }
            41 => {
                dark::route(r, i, &mut w, trader.unwrap(), city);
                let unit = coastal_builder.unwrap();
                w.move_unit(unit, p(3815));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, i.farm).unwrap();
                economy::apply_build_improvement(r, i, &mut w, unit, p(3815), i.farm);
            }
            42 => {
                economy::citizens::lock(r, &mut w, city, p(3816), 0);
            }
            43 => w
                .player_mut(a)
                .unwrap()
                .set_current_civic(Some(i.c_state_workforce)),
            48 => {
                dark::ship(r, i, &mut w, city);
                dark::pause(r, &mut w, city, dark::harbor(i, 3817));
                dark::pause(r, &mut w, second, dark::harbor(i, 3570));
            }
            50 => {
                w.player_mut(a)
                    .unwrap()
                    .set_current_civic(Some(i.c_political_philosophy));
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
                    r,
                    i,
                    &mut w,
                    a,
                    unit,
                    site,
                    String::new(),
                ));
                builder = Some(dark::reserve(r, i, &mut w, city, towns[2]));
                economy::allocate_luxuries(r, &mut w, a);
            }
            51 | 53 => dark::mine(r, i, &mut w, towns[2], builder.unwrap(), t),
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
                    r,
                    &mut w,
                    towns[2],
                    ProductionItem::Building(i.monument),
                    24000,
                );
                government::can_adopt_government(r, w.state(), a, i.autocracy).unwrap();
                government::adopt(r, &mut w, a, i.autocracy);
                let card = r
                    .policies
                    .iter()
                    .find(|d| d.key == "charismatic_leader")
                    .unwrap()
                    .kind;
                // Re-enact this card on T62 and T64.
                // Urban Planning fills the wildcard as a control.
                let cards = [i.discipline, i.colonization, card, i.urban_planning];
                government::prepare(
                    r,
                    w.state(),
                    w.state().players().get(a).unwrap(),
                    government::Loadout::Auto(&cards),
                )
                .unwrap()
                .unwrap()
                .apply(r, &mut w, a);
            }
            58 => {
                // A temporary Cattle Pasture is one way to account for
                // the extra Production. It does not survive to T147.
                let unit = coastal_builder.unwrap();
                w.move_unit(unit, p(3485));
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                economy::can_build_improvement(r, w.state(), a, unit, i.pasture).unwrap();
                economy::apply_build_improvement(r, i, &mut w, unit, p(3485), i.pasture);
                let row = &pair["cities"][3];
                assert_eq!(row["founded"], 58);
                w.move_unit(settler.unwrap(), p(num(&row["plot"])));
                towns.push(crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    a,
                    settler.take().unwrap(),
                    p(num(&row["plot"])),
                    String::new(),
                ));
                let cost = economy::plot_purchase_cost(r, w.state(), a, towns[3], p(3321)).unwrap();
                assert_eq!(cost, 6500);
                economy::purchase_plot(r, &mut w, towns[3], p(3321), cost);
                order(&mut w, towns[3], dark::harbor(i, 3403));
            }
            61 | 65 | 74 => {
                if t == 61 {
                    dark::buy(
                        r,
                        &mut w,
                        towns[3],
                        ProductionItem::Building(i.granary),
                        26000,
                    );
                }
                dark::harbors(r, i, &mut w, &towns, t);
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
                progression::grant_civic(r, &mut w, a, i.c_defensive_tactics);
            }
            64 => {
                let rt = SimRuntime::rebuild(w.state());
                economy::grant_building(r, &mut w, &rt, towns[3], i.monument);
            }
            66 => {
                let player = w.state().players().get(a).unwrap();
                assert_eq!((player.influence_points, player.envoys_available), (100, 1));
                crate::diplomacy::apply_send_envoy(&mut w, a, bologna);
                assert_eq!(w.state().suzerain(bologna), Some(a));
            }
            70 | 73 => {
                let rt = SimRuntime::rebuild(w.state());
                economy::complete_item(
                    r,
                    &mut w,
                    &rt,
                    if t == 70 { second } else { city },
                    ProductionItem::Building(i.lighthouse),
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
            economy::can_build_improvement(r, w.state(), a, unit, i.quarry).unwrap();
            economy::apply_build_improvement(r, i, &mut w, unit, site, i.quarry);
            assert!(
                w.state()
                    .players()
                    .get(a)
                    .unwrap()
                    .tech_boosts
                    .contains(i.masonry.index())
            );
        }
        if t == 62 || t == 64 {
            dark::cards(r, i, &mut w, t);
        }
        if t == 68 {
            // End the conditional Pasture control. The independent Artemis
            // check uses only the five surviving improvement references.
            w.set_improvement(p(3485), c6_core::ImprovementKind::NONE);
        }
        if t == 48 || t == 51 {
            dark::receipt(&mut w);
        }
        crate::diplomacy::award_favor(r, &mut w);
        economy::trade::settle_routes(r, &mut w, a);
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
                i.c_early_empire
            } else {
                i.c_state_workforce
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
    dark::currency(r, i, w.state().clone(), &pair, towns[3]);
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
            progression::grant_civic(r, &mut w, a, civic);
        } else {
            let key = name.strip_prefix("BUILDING_").unwrap();
            let building = r
                .buildings
                .iter()
                .find(|b| b.key.eq_ignore_ascii_case(key))
                .unwrap()
                .kind;
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, &mut w, &rt, city, ProductionItem::Building(building));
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

// Use the submitted sites to test event order. Acquiring the Oil tile
// before Young activates makes the discovery visible in the event stream.
#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the modifier object references"]
fn gotm_218_opening_person_actions() {
    use c6_rules::great_people::{
        actions::{Effect, Legacy},
        individuals,
    };
    use c6_rules::{Channel, GreatPersonClass};
    use c6_state::great_people::Past;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pair["person_actions"],
        serde_json::json!([
            "GREATPERSON_2INDUSTRIALMODERNTECHBOOSTS",
            "GREATPERSON_REVEAL_OIL",
            "GREATPERSON_CHING_SHIH_ACTIVE",
            "GREATPERSON_CHING_SHIH_ACTIVE_PLUNDER_BONUS"
        ])
    );
    let (r, i) = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    w.set_active_player(a);
    w.set_turn(147);
    let capital =
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(3733), String::new());
    let host =
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(2880), String::new());
    assert_eq!(pair["end"]["plots"][2877]["r"], "RESOURCE_OIL");
    assert_eq!(
        pair["end"]["plots"][2877]["oc"],
        pair["end"]["plots"][2880]["oc"]
    );
    w.set_resource(p(2877), i.oil);
    w.claim_plot_for_city(host, p(2877));
    w.update_player_sight(a, |s, _, _| {
        s.discovered.insert(2877);
    });
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        capital,
        ProductionItem::District {
            kind: i.campus,
            plot: p(3649),
        },
    );
    let ship = world::spawn_unit(r, &mut w, a, i.caravel, p(2880), None);
    let bonus = |s: &GameState, id| {
        crate::modifiers::unit_bonus(
            r,
            s,
            s.units().get(id).unwrap(),
            Channel::PlunderYieldPercent,
        )
    };
    assert_eq!(bonus(w.state(), ship), 0);
    for (turn, key, plot) in [(140, "james_young", 3649), (143, "ching_shih", 3817)] {
        let (person, d) = individuals().find(|(_, d)| d.key == key).unwrap();
        let unit = world::spawn_unit(
            r,
            &mut w,
            a,
            r.great_people_units[d.class as usize].unwrap(),
            p(plot),
            None,
        );
        w.edit_unit(unit, |u| u.charges = d.action_charges);
        w.edit_great_people(|g| {
            g.past.push(Past {
                person,
                turn,
                cost: 545,
                recipient: Some((a, unit)),
            })
        });
        let rt = SimRuntime::rebuild(w.state());
        let plan =
            progression::great_people::actions::prepare(i, r, w.state(), &rt, a, unit).unwrap();
        let before = w.state().players().get(a).unwrap().gold_precise();
        let mut events = Vec::new();
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        events.clear();
        plan.apply(r, i, &mut w, &rt, a, &mut events);
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        let player = w.state().players().get(a).unwrap();
        if d.class == GreatPersonClass::Scientist {
            let mut reports = events.iter().filter(|e| {
                matches!(
                    e,
                    GameEvent::ResearchBoosted { .. } | GameEvent::ResourceDiscovered { .. }
                )
            });
            for _ in 0..2 {
                assert!(matches!(
                    reports.next(),
                    Some(GameEvent::ResearchBoosted {
                        reward: c6_rules::boosts::Reward::Eureka(_),
                        ..
                    })
                ));
            }
            assert_eq!(
                reports.next(),
                Some(&GameEvent::ResourceDiscovered {
                    player: a,
                    plot: p(2877),
                    resource: i.oil
                })
            );
            assert!(player.sees_resource(r.resource(i.oil)));
            assert!(!player.has_tech(r.resource(i.oil).reveal_tech.unwrap()));
        } else {
            assert_eq!(
                d.action().unwrap().effects,
                [Effect::Gold(500), Effect::Retire(Legacy::ChingPlunder)]
            );
            assert_eq!(player.gold_precise() - before, 500 * 6400);
            assert_eq!(bonus(w.state(), ship), 60);
            let admiral = world::spawn_unit(r, &mut w, a, i.great_admiral, p(2796), None);
            assert_eq!(bonus(w.state(), admiral), 0);
        }
    }
}
