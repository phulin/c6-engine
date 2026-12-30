//! Seat 1 construction and exploration milestones.
use super::*;
use crate::WorldMut;
use crate::state::MomentKey;
use crate::world::spawn_unit;
use c6_core::{DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_babylon_satellite_meets_korea_then_egypt() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [owner, korea, egypt] = [1, 5, 3].map(PlayerId::new);
    crate::traits::initialize(&mut w, owner, r.leader(Some(Leader::Hammurabi)).unwrap());
    let mut found = |seat: u32, site: u32| {
        assert!(
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["owner"] == seat
                    && c["plot"] == site
                    && c["Population"]["229"].is_number())
        );
        let actor = PlayerId::new(seat);
        let p = PlotId::new(site);
        let u = spawn_unit(&mut w, actor, UnitKind::Settler, p, None);
        crate::lifecycle::apply_found_city(&mut w, actor, u, p, String::new())
    };
    let capital = found(1, 1358);
    found(5, 1989);
    found(3, 3075);
    // The last two missing pairs are established by serials 2032–35.
    for a in 0..8 {
        for b in a + 1..8 {
            if a != 1 || !matches!(b, 3 | 5) {
                w.set_met(PlayerId::new(a), PlayerId::new(b));
            }
        }
    }
    // Restore world-first and personal awards independently of current sight.
    for (site, first) in [(1325, 5), (1616, 1), (1680, 6), (3486, 0), (3855, 7)] {
        let wonder = w.state().board().natural_wonder(PlotId::new(site)).unwrap();
        w.remember_moment(PlayerId::new(first), MomentKey::DiscoveredWonder(wonder));
        if site == 1680 {
            w.remember_moment(owner, MomentKey::DiscoveredWonder(wonder));
        }
    }
    let scores = |w: &WorldMut<'_>| {
        [owner, korea, egypt].map(|id| w.state().players().get(id).unwrap().ages.era_score)
    };
    let [a, b, c] = scores(&w);
    w.set_turn(229);
    economy::complete_item(
        &mut w,
        capital,
        ProductionItem::Project(c6_core::ProjectKind::EarthSatellite),
    );
    assert!(w.state().diplomacy().has_met(owner, korea));
    assert!(w.state().diplomacy().has_met(owner, egypt));
    // Three wonders, one ordinary contact, all majors, satellite.
    assert_eq!(scores(&w), [a + 3 + 1 + 3 + 4, b + 3, c + 3]);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_oxford_grants_precede_flight_and_rail_connects_the_capital() {
    use c6_core::{MovementPoints, RouteTier, StockRng};
    use c6_rules::Era;

    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(1);
    crate::traits::initialize(&mut w, owner, r.leader(Some(Leader::Hammurabi)).unwrap());
    let mut found = |site: u32| {
        assert!(
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["owner"] == 1
                    && c["plot"] == site
                    && c["Population"]["129"].is_number())
        );
        let p = PlotId::new(site);
        let u = spawn_unit(&mut w, owner, UnitKind::Settler, p, None);
        crate::lifecycle::apply_found_city(&mut w, owner, u, p, String::new())
    };
    let capital = found(1358);
    found(1193);
    w.set_turn(129);
    w.set_world_era(Era::Renaissance);
    let plot = PlotId::new(1443);
    w.claim_plot_for_city(capital, plot);
    let kind = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 69)
        .unwrap()
        .kind;
    // A controlled pool, not the unrecorded research tree. Give Babylon
    // all earlier technologies and select Refining then Steel after the
    // two free border acquisitions. Steel is just a control.
    for t in r.techs.iter().filter(|t| t.era < Era::Modern) {
        w.player_mut(owner).unwrap().techs.insert(t.kind.index());
    }
    *w.gameplay_rng() = StockRng::from_seed(88);
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let before = score(w.state());
    w.runtime_mut().take_trace().into_iter().count();
    economy::complete_item(&mut w, capital, ProductionItem::Wonder { kind, plot });
    let events: Vec<_> = w
        .runtime_mut()
        .take_trace()
        .into_iter()
        .filter_map(|d| match d {
            crate::Observation::TechCompleted { player, tech } if player == owner => {
                Some((Some(r.tech(tech).collection_index), 0))
            }
            crate::Observation::EraScoreAwarded { player, points, .. } if player == owner => {
                Some((None, points))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        events,
        [
            (None, 2),
            (Some(68), 0),
            (Some(45), 0),
            (Some(43), 0),
            (None, 4)
        ]
    );
    assert_eq!(score(w.state()), before + 6);

    // Only the connecting placement is dated. Restore the two surviving
    // intermediate segments and leave both city centers on ordinary roads.
    w.set_turn(181);
    w.set_world_era(Era::Industrial);
    for site in [1359, 1360] {
        w.set_route(PlotId::new(site), RouteTier::Railroad);
    }
    let gap = PlotId::new(1276);
    let engineer = spawn_unit(&mut w, owner, UnitKind::MilitaryEngineer, gap, None);
    let charges = w.state().units().get(engineer).unwrap().charges;
    let p = w.player_mut(owner).unwrap();
    p.strategic_stock[ResourceKind::Iron.index()] = 1;
    p.strategic_stock[ResourceKind::Coal.index()] = 1;
    let before = score(w.state());
    let order = economy::routes::prepare(r, w.state(), owner, engineer).unwrap();
    order.apply(&mut w, owner);
    assert_eq!(score(w.state()), before + 3);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::RailroadConnection))
    );
    let p = w.state().players().get(owner).unwrap();
    assert_eq!(
        (
            p.strategic_amount(ResourceKind::Iron),
            p.strategic_amount(ResourceKind::Coal)
        ),
        (0, 0)
    );
    let unit = w.state().units().get(engineer).unwrap();
    assert_eq!(
        (unit.charges, unit.movement),
        (charges, MovementPoints::ZERO)
    );
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_panama_roads_precede_navigation_and_the_canal_scores_first() {
    use c6_core::{MovementPoints, RouteTier};
    use c6_rules::Era;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let entity = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["owner"] == 1 && c["plot"] == 1858)
        .unwrap();
    assert_eq!(entity["WondersConstructed"]["215"], 0);
    assert_eq!(entity["WondersConstructed"]["216"], 1);
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(1);
    crate::traits::initialize(&mut w, owner, r.leader(Some(Leader::Hammurabi)).unwrap());
    let [center, coast, plot, extension] = [1858, 1771, 1772, 1773].map(PlotId::new);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, center, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, center, String::new());
    w.claim_plot_for_city(city, plot);
    // T193 Satellites and T222's first Future tech bracket the player era.
    // Computers supplies a controlled +25% tourism modifier.
    w.set_world_era(Era::Modern);
    let p = w.player_mut(owner).unwrap();
    p.era = Era::Information;
    for tech in r.techs.iter().filter(|t| t.era <= Era::Modern) {
        p.techs.insert(tech.kind.index());
    }
    p.techs.insert(TechKind::Computers.index());
    let kind = r
        .wonders
        .iter()
        .find(|w| w.collection_index == 126)
        .unwrap()
        .kind;
    let item = ProductionItem::Wonder { kind, plot };
    // Without the surviving Aqueduct, the northeast axis to the reef
    // wins first and reserves 1857 instead of the recorded Canal.
    let aqueduct = PlotId::new(1857);
    let mut empty = w.state().clone();
    order(
        &mut empty.world_mut(&mut crate::SimRuntime::setup()),
        city,
        item,
    );
    assert!(empty.board().district(aqueduct).is_some());
    assert!(empty.board().district(extension).is_none());
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Aqueduct,
            plot: aqueduct,
        },
    );
    order(&mut w, city, item);
    let b = w.state().board();
    let d = b.district(extension).unwrap();
    assert!(!w.state().districts().get(d).unwrap().completed);
    assert_eq!(b.route(plot), RouteTier::Modern);
    assert_eq!(b.route(extension), RouteTier::None);
    assert!(!b.center_sea_access(center));
    let ship = spawn_unit(&mut w, owner, UnitKind::Galley, coast, None);
    let rt = SimRuntime::rebuild(w.state());
    assert!(
        crate::movement::prepare_step(
            crate::World::from_parts(r, w.state(), &rt),
            owner,
            ship,
            plot
        )
        .is_err()
    );
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(Difficulty::Deity));
    // Hold the happiness tier neutral and isolate the change, without
    // assuming particular sources for the existing 26 Gold.
    w.edit_city(city, |c| c.luxury_amenities = 1);
    assert!((0..=2).contains(&economy::city_net_amenities(r, w.state(), city)));
    let gold = economy::city_yields(r, w.state(), city).gold;
    w.set_turn(215);
    w.runtime_mut().take_trace().into_iter().count();
    assert_eq!(economy::credit_production(&mut w, city, 92000), Some(item));
    let scores: Vec<_> = w
        .runtime_mut()
        .take_trace()
        .into_iter()
        .filter_map(|delta| match delta {
            crate::Observation::EraScoreAwarded { player, points, .. } if player == owner => {
                Some(points)
            }
            _ => None,
        })
        .collect();
    assert_eq!(scores, [2, 3]);
    assert!(w.state().history().contains(&(owner, MomentKey::Canal)));
    assert_eq!(
        crate::progression::culture::city_tourism_per_turn(r, w.state(), city),
        Some(6)
    );
    assert_eq!(entity["Tourism"]["216"], 6);
    let delta = economy::city_yields(r, w.state(), city).gold - gold;
    assert_eq!(r.wonder(kind).yields.gold, 1000);
    assert_eq!(delta, 2000);
    assert_eq!(
        num(&entity["Gold"]["215"]) + delta as u32 / 100,
        num(&entity["Gold"]["216"])
    );
    let s = w.state();
    assert!(s.districts().get(d).unwrap().completed);
    assert_eq!(s.board().route(extension), RouteTier::Modern);
    assert!(s.board().center_sea_access(center));
    let rt = SimRuntime::rebuild(s);
    for (a, b) in [(coast, plot), (plot, extension), (extension, center)] {
        crate::movement::evaluate_step(
            crate::World::from_parts(r, s, &rt),
            ship,
            a,
            b,
            false,
            false,
        )
        .unwrap();
    }
    let soldier = spawn_unit(&mut w, owner, UnitKind::Warrior, plot, None);
    let rt = SimRuntime::rebuild(w.state());
    let step = crate::movement::prepare_step(
        crate::World::from_parts(r, w.state(), &rt),
        owner,
        soldier,
        extension,
    )
    .unwrap();
    assert_eq!(step.cost, MovementPoints::HALF);
    assert!(!step.next_embarked);

    // Reconstruct placement after DoCulture, using the two independent
    // lifetime totals to distinguish the two otherwise identical mountains.
    let ski = ImprovementKind::SkiResort;
    w.player_mut(owner)
        .unwrap()
        .civics
        .insert(r.improvement(ski).prereq_civic.unwrap().index());
    let mut expected = 0;
    for turn in 216..=242 {
        w.set_turn(turn);
        let rate = crate::progression::culture::city_tourism_per_turn(r, w.state(), city).unwrap();
        assert_eq!(entity["Tourism"][turn.to_string()], rate, "T{turn}");
        expected += rate;
        crate::progression::culture::settle_tourism(&mut w, owner);
        if turn == 222 {
            let future = r.techs.iter().find(|t| t.era == Era::Future).unwrap();
            w.player_mut(owner)
                .unwrap()
                .techs
                .insert(future.kind.index());
            crate::progression::activate_era(&mut w, owner);
        }
        if matches!(turn, 230 | 234) {
            let (site, origin) = if turn == 230 {
                (1941, 1858)
            } else {
                (1860, 1859)
            };
            assert_eq!(pair["end"]["plots"][site]["im"], "IMPROVEMENT_SKI_RESORT");
            let site = PlotId::new(site as u32);
            if w.state().board().city_owner(site).is_none() {
                w.claim_plot_for_city(city, site);
            }
            let builder = spawn_unit(&mut w, owner, UnitKind::Builder, PlotId::new(origin), None);
            let net = economy::city_net_amenities(r, w.state(), city);
            assert!(crate::movement::infrastructure::can_build_adjacent(
                r,
                w.state(),
                owner,
                builder,
                site,
                ski
            ));
            economy::apply_build_improvement(&mut w, builder, site, ski);
            assert_eq!(economy::city_net_amenities(r, w.state(), city), net + 1);
            assert_eq!(w.state().board().route(site), RouteTier::None);
        }
    }
    let ledger = &w.state().players().get(owner).unwrap().tourism.locations;
    assert_eq!(expected, 282);
    for (site, total) in [(1772, 182), (1941, 60), (1860, 40)] {
        assert_eq!(
            ledger
                .iter()
                .find(|row| row.plot == PlotId::new(site))
                .unwrap()
                .lifetime,
            total
        );
    }
}

fn mali_coast() -> (Value, GameState, c6_core::CityId, c6_core::CityId) {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let mut found = |site| {
        let p = PlotId::new(site);
        let settler = spawn_unit(&mut w, actor, UnitKind::Settler, p, None);
        crate::lifecycle::apply_found_city(&mut w, actor, settler, p, String::new())
    };
    let capital = found(3059);
    let city = found(2708);
    let resort = r.improvements.iter().find(|d| d.seaside_resort).unwrap();
    let pl = w.player_mut(actor).unwrap();
    pl.techs.insert(resort.prereq_tech.unwrap().index());
    pl.techs.insert(TechKind::Computers.index());
    pl.civics.insert(r.forest_planting.unwrap().index());
    // Restore the district pair and surviving neighbor on the T215 ring.
    for (site, kind) in [
        (2791, DistrictKind::TheaterSquare),
        (2876, DistrictKind::HolySite),
    ] {
        let plot = PlotId::new(site);
        if w.state().board().city_owner(plot).is_none() {
            w.claim_plot_for_city(city, plot);
        }
        w.set_feature(plot, Feature::None);
        economy::complete_item(&mut w, city, ProductionItem::District { kind, plot });
    }
    let wonder = |n| {
        r.wonders
            .iter()
            .find(|d| d.collection_index == n)
            .unwrap()
            .kind
    };
    w.complete_wonder(wonder(96), capital, PlotId::new(2976));
    (pair, state, capital, city)
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_mali_resort_gold_and_tourism_before_and_after_eiffel() {
    use crate::progression::{culture, parks};
    let (pair, mut state, capital, city) = mali_coast();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let resort = r.improvements.iter().find(|d| d.seaside_resort).unwrap();
    let sites = [2875, 2707].map(PlotId::new);
    for (turn, plot) in [215, 216].into_iter().zip(sites) {
        w.set_turn(turn);
        if w.state().board().city_owner(plot).is_none() {
            w.claim_plot_for_city(city, plot);
        }
        assert_eq!(w.state().board().feature(plot), Feature::Woods);
        assert_eq!(parks::appeal(r, w.state(), plot), 6);
        // The save doesn't date either clearing.
        w.set_feature(plot, Feature::None);
        assert_eq!(parks::appeal(r, w.state(), plot), 5);
        let builder = spawn_unit(&mut w, actor, UnitKind::Builder, plot, None);
        economy::can_build_improvement(r, w.state(), actor, builder, resort.kind).unwrap();
        let before = w.state().players().get(actor).unwrap().ages.era_score;
        economy::apply_build_improvement(&mut w, builder, plot, resort.kind);
        assert_eq!(
            w.state().players().get(actor).unwrap().ages.era_score - before,
            if turn == 215 { 4 } else { 0 }
        );
        assert_eq!(
            economy::plot_yields(r, w.state(), plot, Some(actor)).gold,
            500
        );
    }
    let tourism = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    assert_eq!(tourism(w.state()), 12);
    w.set_turn(224);
    w.complete_wonder(eiffel(), capital, PlotId::new(3060));
    assert_eq!(tourism(w.state()), 17);
    for plot in sites {
        let tile = &pair["end"]["plots"][plot.index()];
        assert_eq!(tile["im"], "IMPROVEMENT_BEACH_RESORT");
        assert_eq!(tile["p"], true);
        assert_eq!(
            economy::plot_yields(r, w.state(), plot, Some(actor)).gold,
            700
        );
        w.set_improvement_pillaged(plot, true);
        assert_eq!(tile["saved_appeal"], parks::appeal(r, w.state(), plot));
        assert_eq!(
            economy::plot_yields(r, w.state(), plot, Some(actor)).gold,
            0
        );
    }
    assert_eq!(tourism(w.state()), 15);
}

fn eiffel() -> c6_core::WonderKind {
    stock_rules()
        .wonders
        .iter()
        .find(|d| d.collection_index == 72)
        .unwrap()
        .kind
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_mali_coast_location_totals() {
    use c6_rules::Era;
    let (_, mut state, capital, city) = mali_coast();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let resort = r.improvements.iter().find(|d| d.seaside_resort).unwrap();
    let environmentalism = r
        .civics
        .iter()
        .find(|d| d.key == "environmentalism")
        .unwrap()
        .kind;
    // One compatible timeline. The per-location ledger constrains the
    // number of turns at each rate but cannot date individual pillages.
    for turn in 216..=243 {
        w.set_turn(turn);
        match turn {
            216 | 217 => {
                let p = PlotId::new(if turn == 216 { 2875 } else { 2707 });
                if w.state().board().city_owner(p).is_none() {
                    w.claim_plot_for_city(city, p);
                }
                w.set_feature(p, Feature::None);
                w.set_improvement(p, resort.kind);
            }
            225 => {
                w.complete_wonder(eiffel(), capital, PlotId::new(3060));
                w.player_mut(actor).unwrap().era = Era::Atomic;
            }
            226 => w.set_improvement_pillaged(PlotId::new(2707), true),
            227 => w.player_mut(actor).unwrap().era = Era::Information,
            237 => {
                w.player_mut(actor)
                    .unwrap()
                    .civics
                    .insert(environmentalism.index());
            }
            240 => {
                w.player_mut(actor).unwrap().era = Era::Future;
                w.set_improvement_pillaged(PlotId::new(2875), true);
            }
            _ => {}
        }
        crate::progression::culture::settle_tourism(&mut w, actor);
    }
    let ledger = &w.state().players().get(actor).unwrap().tourism.locations;
    for (site, total) in [(2875, 216), (2707, 196), (3060, 102)] {
        assert_eq!(
            ledger
                .iter()
                .find(|row| row.plot == PlotId::new(site))
                .unwrap()
                .lifetime,
            total,
            "plot {site}"
        );
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_borsippa_specialists_solar_power_and_ski_amenities() {
    use crate::progression::culture;
    use c6_core::Yields;
    use c6_rules::{CityState, Era};
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let entity = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["owner"] == 1 && c["plot"] == 1858)
        .unwrap();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(1);
    crate::traits::initialize(&mut w, actor, r.leader(Some(Leader::Hammurabi)).unwrap());
    let mut found = |q| {
        let plot = PlotId::new(q);
        let u = spawn_unit(&mut w, actor, UnitKind::Settler, plot, None);
        crate::lifecycle::apply_found_city(&mut w, actor, u, plot, String::new())
    };
    let factory = found(1523);
    let first_park = found(849);
    let games = found(1612);
    let city = found(1858);
    w.set_turn(216);
    let p = w.player_mut(actor).unwrap();
    p.set_computer_difficulty(Some(Difficulty::Deity));
    p.era = Era::Information;
    for t in r.techs.iter().filter(|t| t.era <= Era::Information) {
        p.techs.insert(t.kind.index());
    }
    p.civics.insert(
        r.civics
            .iter()
            .find(|c| c.key == "feudalism")
            .unwrap()
            .kind
            .index(),
    );
    let policy = |key| r.policies.iter().find(|d| d.key == key).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "fascism")
            .unwrap()
            .kind,
    );
    let research = policy("military_research");
    for card in [policy("third_alternative"), research] {
        p.civics.insert(card.prereq_civic.unwrap().index());
        assert!(crate::progression::policy_available(
            &p,
            Era::Information,
            card
        ));
        p.active_policies_mut().push(card.kind);
    }
    // Surviving market, bank and stock exchange adjustments are +4/+8/+6.
    // Supply representative Trade tokens without asserting diplomatic history.
    for (name, n) in [(CityState::Cahokia, 3), (CityState::Zanzibar, 6)] {
        let minor = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        w.player_mut(minor).unwrap().city_state = Some(name);
        w.set_met(actor, minor);
        w.add_envoys(actor, minor, n);
    }
    for (host, q, key) in [
        (factory, 1607, "industrial_zone"),
        (city, 2027, "encampment"),
        (city, 1774, "commercial_hub"),
        (city, 1859, "dam"),
        (city, 1857, "aqueduct"),
        (city, 1773, "canal"),
        (first_park, 680, "water_entertainment_complex"),
    ] {
        let plot = PlotId::new(q);
        w.transfer_territory(host, plot);
        let kind = r.districts.iter().find(|d| d.key == key).unwrap().kind;
        economy::complete_item(&mut w, host, ProductionItem::District { kind, plot });
    }
    for (host, q, index) in [(games, 1779, 55), (city, 1772, 126)] {
        let plot = PlotId::new(q);
        w.transfer_territory(host, plot);
        let kind = r
            .wonders
            .iter()
            .find(|d| d.collection_index == index)
            .unwrap()
            .kind;
        w.complete_wonder(kind, host, plot);
    }
    w.add_city_building(factory, c6_core::BuildingKind::Factory);
    w.edit_city(factory, |c| c.power_supplied = 2);
    for index in [2, 6, 10, 15, 19, 22] {
        let k = r
            .buildings
            .iter()
            .find(|d| d.collection_index == index)
            .unwrap()
            .kind;
        w.add_city_building(city, k);
    }
    for (q, n) in [(1858, 2), (1942, 1), (1774, 1)] {
        w.add_fertility(PlotId::new(q), Yields::whole(n, 0, 0, 0, 0, 0));
    }
    let solar = r
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind;
    for (q, k) in [
        (1942, ImprovementKind::Farm),
        (1943, solar),
        (2028, solar),
        (1856, ImprovementKind::Plantation),
        (1940, ImprovementKind::Plantation),
        (2111, ImprovementKind::Plantation),
    ] {
        let plot = PlotId::new(q);
        w.transfer_territory(city, plot);
        let tile = &pair["end"]["plots"][q as usize];
        assert_eq!(
            tile["im"],
            format!("IMPROVEMENT_{}", r.improvement(k).key.to_uppercase())
        );
        if let Some(key) = tile["r"].as_str() {
            let res = r
                .resources
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(&key[9..]))
                .unwrap();
            w.set_resource(plot, res.kind);
        }
        if q != 2111 && q != 2028 {
            w.set_improvement(plot, k);
        }
    }
    // Before the submitted turn the assignment dates are inferred. The
    // city gets one representative luxury throughout this reconstruction.
    let building = |j| {
        r.buildings
            .iter()
            .find(|d| d.collection_index == j)
            .unwrap()
            .kind
    };
    w.edit_city(city, |c| {
        c.population = 8;
        c.luxury_amenities = 1;
    });
    let academy = ProductionItem::Building(building(28));
    let repair = ProductionItem::RepairBuilding(building(10));
    let bank = ProductionItem::Building(building(21));
    w.pillage_building(city, building(10));
    for turn in 216..=243 {
        w.set_turn(turn);
        match turn {
            223 => w.player_mut(actor).unwrap().era = Era::Future,
            225 => {
                // Space Race would obsolete Military Research. The save
                // does not distinguish obsolescence from manual removal.
                w.player_mut(actor)
                    .unwrap()
                    .civics
                    .insert(research.obsolete_civic.unwrap().index());
                assert!(crate::progression::expire_policies(&mut w, actor));
            }
            228 => w.set_improvement(PlotId::new(2028), solar),
            230 => {
                // The earlier Water Park at 680 took Babylon's free Ferris Wheel.
                let kind = r.building(building(99)).district;
                let plot = PlotId::new(1771);
                w.transfer_territory(city, plot);
                economy::complete_item(&mut w, city, ProductionItem::District { kind, plot });
                assert!(
                    w.state()
                        .cities()
                        .get(first_park)
                        .unwrap()
                        .has_building(building(99))
                );
                assert!(
                    !w.state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .has_building(building(99))
                );
            }
            231 | 235 => {
                let q = PlotId::new(if turn == 231 { 1941 } else { 1860 });
                w.transfer_territory(city, q);
                w.set_improvement(q, ImprovementKind::SkiResort);
            }
            236 => w.set_improvement(PlotId::new(2111), ImprovementKind::Plantation),
            240 => w.add_city_building(city, building(27)),
            241 => w.edit_city(city, |c| c.population = 9),
            243 => w.transfer_territory(city, PlotId::new(1855)),
            _ => {}
        }
        economy::reassign_citizens(&mut w, city);
        let start = match turn {
            216 => Some((academy, 8)),
            224 => Some((repair, 1)),
            225 => Some((bank, 5)),
            _ => None,
        };
        if let Some((item, turns)) = start {
            economy::can_produce(r, w.state(), city, item).unwrap();
            let c = w.state().cities().get(city).unwrap();
            let cost = economy::city_production_cost_hundredths(r, w.state(), c, item);
            assert_eq!(
                economy::forecast_turns(r, w.state(), c, item, 0),
                Some(turns)
            );
            economy::queue::place_order(
                &mut w,
                city,
                crate::state::ProductionOrder {
                    item,
                    cost,
                    progress: 0,
                    fraction: 0,
                },
                false,
            );
        }
        let actual = economy::city_output_whole(r, w.state(), city);
        let observed = ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
            .map(|k| num(&entity[k][turn.to_string()]) as i32);
        assert_eq!(
            actual,
            observed,
            "T{turn} {:?}",
            w.state().cities().get(city).unwrap().worked_plots
        );
        assert_eq!(
            entity["Tourism"][turn.to_string()],
            culture::city_tourism_per_turn(r, w.state(), city).unwrap()
        );
        let c = w.state().cities().get(city).unwrap();
        let specialists = c
            .worked_plots
            .iter()
            .filter(|&&q| q == PlotId::new(2027))
            .count();
        if turn < 240 {
            assert_eq!(specialists, if (224..228).contains(&turn) { 3 } else { 2 });
        }
        assert_eq!(
            entity["BuildingsConstructed"][turn.to_string()],
            c.buildings.iter_ones().count()
        );
        if turn < 230 {
            let (expected, overflow) = match turn {
                223 => (Some(academy), 600),
                224 => (Some(repair), 2600),
                229 => (Some(bank), 1600),
                _ => (None, 0),
            };
            let gain = economy::city_yields(r, w.state(), city).production;
            assert_eq!(
                economy::credit_production(&mut w, city, gain),
                expected,
                "T{turn}"
            );
            assert_eq!(
                w.state().cities().get(city).unwrap().production_overflow,
                overflow
            );
        }
    }
    let c = w.state().cities().get(city).unwrap();
    let mut worked = c.worked_plots.clone();
    worked.sort_unstable();
    assert_eq!(
        worked,
        [1774, 1774, 1855, 1856, 1940, 1942, 1943, 2028, 2111].map(PlotId::new)
    );
    assert_eq!(economy::power::free_power(r, w.state(), c), 4);
    // A controlled disruption removes one unit of worked Gold and the
    // powered +7 Gold. This is independent of the saved turn sequence.
    w.edit_city(city, |c| c.luxury_amenities = 2);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 3);
    let happy = economy::city_output_whole(r, w.state(), city);
    assert_eq!(happy, [23, 52, 157, 4, 13, 0]);
    w.set_improvement_pillaged(PlotId::new(2028), true);
    assert_eq!(economy::city_output_whole(r, w.state(), city)[2], 140);
    culture::settle_tourism(&mut w, actor);
    for (q, n) in [
        (1856, 0),
        (1940, 0),
        (2111, 0),
        (1941, 5),
        (1860, 5),
        (1772, 7),
    ] {
        assert_eq!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .tourism
                .locations
                .iter()
                .find(|l| l.plot == PlotId::new(q))
                .unwrap()
                .lifetime,
            n
        );
    }
}
