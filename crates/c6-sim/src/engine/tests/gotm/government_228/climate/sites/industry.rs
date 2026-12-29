//! A production district, the resulting birth location and recruitment news.
use super::*;
use crate::progression::great_people as gp;
use c6_rules::{DistrictRole, GreatPersonClass, great_people::individuals};
use c6_state::{
    Delta, MomentKey,
    intelligence::{Contact, Gossip, Occurrence as News},
};

fn contact(w: &mut WorldMut<'_>, actor: PlayerId) {
    // The private archive begins with the first visibility history.
    w.edit_intelligence(|intel| {
        intel.record(
            PlayerId::new(1),
            actor,
            Contact {
                since: 1,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
}

#[test]
fn recruitment_news_follows_replacement_and_keeps_the_granted_unit() {
    let (r, _) = stock_rules();
    let (mut s, actor, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    gp::initialize(r, &mut w);
    contact(&mut w, actor);
    let class = GreatPersonClass::Engineer;
    let offer = w.state().great_people().offer(class).unwrap();
    let start = w.pending_changes().entries().len();
    assert!(gp::free_person(r, &mut w, actor, class));
    let changes = &w.pending_changes().entries()[start..];
    let archive = changes
        .iter()
        .position(|d| matches!(d, Delta::IntelligenceChanged))
        .unwrap();
    assert!(
        changes[..archive]
            .iter()
            .filter(|d| matches!(d, Delta::GreatPeopleChanged))
            .count()
            >= 2
    );
    let id = w
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1;
    let kind = w.state().units().get(id).unwrap().kind;
    assert!(w.state().intelligence().occurrences().iter().any(|item|
        matches!(item, News::Incident(i) if i.kind == Gossip::GreatPerson(kind, offer.person))));
}

#[test]
#[ignore = "requires GOTM 228 district serials, city growth and recruitment records"]
fn gotm_228_boston_industry_and_imhotep() {
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let found = |w: &mut WorldMut<'_>, n: usize| {
        let row = &d["cities"][n];
        w.set_turn(num(&row["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        )
    };
    let capital = found(&mut w, 0);
    let baltimore = found(&mut w, 1);
    let boston = found(&mut w, 3);
    let site = PlotId::new(2830);
    assert_eq!(d["opening_sites"][29], serde_json::json!([110, 2830, 124]));
    assert_eq!(d["boston_industry"], serde_json::json!([113, 2830, 3]));
    // Only the neighboring districts relevant to the award. The exact
    // Aqueduct completion is unknown, so check both sides of that event.
    for (city, plot, role) in [
        (capital, 2914, DistrictRole::Government),
        (boston, 2915, DistrictRole::CommercialHub),
        (baltimore, 2655, DistrictRole::IndustrialZone),
    ] {
        let q = PlotId::new(plot);
        w.claim_plot_for_city(city, q);
        complete_site(&mut w, city, q, role);
    }
    w.claim_plot_for_city(boston, site);
    let kind = i.industrial_zone;
    let adjacency = |s: &GameState| economy::district_adjacency_yields(r, s, kind, site).production;
    assert_eq!(adjacency(w.state()), 200);
    let water = PlotId::new(2831);
    w.claim_plot_for_city(boston, water);
    w.set_feature(water, Feature::None);
    complete_site(&mut w, boston, water, DistrictRole::Aqueduct);
    assert_eq!(adjacency(w.state()), 400);
    for (n, city) in [(0, capital), (1, baltimore), (3, boston)] {
        w.edit_city(city, |c| {
            c.population = num(&d["turns"][112]["population"][n]) as u16
        });
    }
    w.set_turn(113);
    // Washington is the personal first. Supply an earlier major's
    // world first and just enough food to reach the next threshold.
    w.remember_moment(PlayerId::new(1), MomentKey::CitySize(10));
    w.edit_age(A, |a| a.era_score = num(&d["turns"][112]["era"]));
    assert!(economy::credit_food(
        &mut w,
        capital,
        economy::food_threshold_hundredths(9)
    ));
    assert_eq!(
        w.state().cities().get(capital).unwrap().population,
        d["turns"][113]["population"][0]
    );
    w.set_feature(site, Feature::None);
    complete_site(&mut w, boston, site, DistrictRole::IndustrialZone);
    assert!(
        w.state()
            .history()
            .contains(&(A, MomentKey::HighAdjacency(kind)))
    );
    assert_eq!(
        w.state().players().get(A).unwrap().ages.era_score,
        d["turns"][113]["era"]
    );
    let row = report(&d, &d["cities"][3]);
    assert_eq!(
        num(&row["Production"]["114"]) - num(&row["Production"]["113"]),
        4
    );
    // The final pair gives one additional point. Mercantilism is
    // recorded only on T117, so the jungle mill cannot date the award.
    for (q, value) in [(2747, 400), (2746, 500)] {
        assert_eq!(d["end"]["plots"][q]["im"], "IMPROVEMENT_LUMBER_MILL");
        w.set_improvement(PlotId::new(q as u32), i.lumber_mill);
        assert_eq!(adjacency(w.state()), value);
    }
    for entry in d["recruitment"].as_array().unwrap() {
        let (_, def) = individuals()
            .find(|(_, def)| def.key == entry["person"])
            .unwrap();
        assert_eq!(
            r.unit(r.great_people_units[def.class as usize].unwrap())
                .key,
            entry["unit"]
        );
    }
    // Isolate the known offer with a sufficient points balance. Its
    // payment method, earlier project awards and activation sites are unknown.
    let entry = &d["recruitment"][2];
    let (person, def) = individuals()
        .find(|(_, def)| def.key == entry["person"])
        .unwrap();
    assert_eq!(entry["person"], "imhotep");
    w.set_turn(num(&entry["turn"]));
    for (n, city) in [(0, capital), (1, baltimore), (3, boston)] {
        w.edit_city(city, |c| {
            c.population = num(&d["turns"][114]["population"][n]) as u16
        });
    }
    contact(&mut w, A);
    gp::initialize(r, &mut w);
    let cost = num(&entry["cost"]) as i32;
    w.edit_great_people(|g| {
        let offer = g.current[def.class as usize].as_mut().unwrap();
        offer.person = person;
        offer.cost = cost;
    });
    w.change_person_points(A, def.class, cost * 100);
    let order = gp::Order::Recruit(person);
    gp::validate(r, w.state(), A, order).unwrap();
    gp::apply(r, &mut w, A, order);
    let id = w
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1;
    let u = w.state().units().get(id).unwrap();
    assert_eq!(u.plot.index(), d["imhotep"][1]);
    assert_eq!(u.charges, 2);
    assert!(w.state().intelligence().occurrences().iter().any(|item|
        matches!(item, News::Incident(v) if v.turn==115 && v.subject==A && v.kind==Gossip::GreatPerson(i.great_engineer,person))));
}

#[test]
#[ignore = "requires GOTM 228 Washington and Cincinnati plots and turn reports"]
fn gotm_228_boston_period_grove() {
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [capital, cincinnati] = [0, 5].map(|n| {
        let row = &d["cities"][n];
        w.set_turn(num(&row["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        )
    });
    let site = PlotId::new(3078);
    w.claim_plot_for_city(capital, site);
    w.set_feature(site, Feature::None);
    // The final assignments are inputs, not evidence of the T114 jobs.
    let plots = [2993, 2994, 3161, 3162].map(PlotId::new);
    for (plot, n) in plots.into_iter().zip([0, 0, 5, 5]) {
        assert_eq!(d["end"]["plots"][plot.index()]["oc"], d["cities"][n]["id"]);
        w.claim_plot_for_city(if n == 0 { capital } else { cincinnati }, plot);
    }
    let appeal = |s: &GameState| plots.map(|p| crate::progression::parks::appeal(r, s, p));
    let before = appeal(w.state());
    complete_site(&mut w, capital, site, DistrictRole::Preserve);
    let after = appeal(w.state());
    assert_eq!(after, before.map(|v| v + 1));
    assert!(after.iter().all(|&v| v >= 4));
    let yields = |s: &GameState| plots.map(|p| economy::plot_yields(r, s, p, Some(A)));
    let base = yields(w.state());
    let grove = r.buildings.iter().find(|b| b.key == "grove").unwrap();
    assert_eq!(grove.cost, 150);
    w.set_turn(114);
    economy::create_building(r, &mut w, capital, grove.kind);
    for (a, b) in yields(w.state()).into_iter().zip(base) {
        assert_eq!(
            (a.food - b.food, a.culture - b.culture, a.faith - b.faith),
            (200, 200, 200)
        );
    }
    for n in [0, 5] {
        let city = report(&d, &d["cities"][n]);
        assert_eq!(num(&city["Faith"]["115"]) - num(&city["Faith"]["114"]), 4);
        assert_eq!(num(&city["Food"]["115"]) - num(&city["Food"]["114"]), 4);
    }
}
