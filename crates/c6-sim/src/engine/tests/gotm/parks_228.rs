//! Final-map controls, not a reconstruction of the lost construction orders.
use super::*;
use crate::state::works::Park;
use crate::{
    CultureOrder,
    progression::{culture, parks},
    world::spawn_unit,
};
use c6_core::{ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{GovernorKind, GovernorPromotion};

#[test]
#[ignore = "requires the prepared Game of the Month 228 save pair"]
fn gotm_228_mountain_appeal_and_park_selection() {
    let path = std::env::var("C6_GOTM_228").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    tourism_controls(&d, final_map(&d));
}

fn before_parks(d: &Value) -> (GameState, Vec<PlotId>) {
    let r = stock_rules();
    assert_eq!(d["seat"]["leader"], "LEADER_T_ROOSEVELT");
    assert_eq!(d["end"]["turn"], 203);
    let mut state = load_map(d, "end", Leader::BullMoose);
    continents_228(&mut state);
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(203);
    w.player_mut(actor)
        .unwrap()
        .civics
        .insert(r.forest_planting.unwrap().index());
    let mut cities = vec![];
    for c in d["cities"].as_array().unwrap() {
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            "Test".into(),
        );
        cities.push((c, city));
    }
    let ps = d["end"]["plots"].as_array().unwrap();
    let mut mountains = vec![];
    for (i, t) in ps.iter().enumerate().filter(|(_, t)| t["o"] == 0) {
        let q = PlotId::new(i as _);
        let city = cities.iter().find(|(c, _)| c["id"] == t["oc"]).unwrap().1;
        w.transfer_territory(city, q);
        if w.state().board().terrain(q) == Terrain::Mountain {
            mountains.push(q);
        }
    }
    // Improvements and pillage contribute even across a foreign border.
    for (i, t) in ps.iter().enumerate() {
        if let Some(key) = t["im"].as_str() {
            let q = PlotId::new(i as _);
            if !w
                .state()
                .board()
                .geometry()
                .neighborhood(q, 1)
                .any(|n| ps[n.index()]["o"] == 0)
            {
                continue;
            }
            let key = key.trim_start_matches("IMPROVEMENT_").to_ascii_lowercase();
            let k = r
                .improvements
                .iter()
                .find(|k| k.key == key)
                .unwrap_or_else(|| panic!("{key}"));
            w.set_improvement(q, k.kind);
            if t["p"] == true {
                w.set_improvement_pillaged(q, true);
            }
        }
    }
    // FeatureAdded in the v6 plot flags. One additional planted tile
    // (2748) has since been cleared for an Aerodrome.
    for i in [
        2489, 2491, 2492, 2573, 2575, 2652, 2738, 2743, 2748, 2749, 2823, 2987, 2988, 2990, 3068,
        3074, 3237, 3319, 3320, 3411, 3488, 3495, 3496, 3581, 3587, 3658, 3667, 3752, 3830, 3908,
        3918, 3923, 3926, 3927, 3992, 4000, 4010, 4085, 4094, 4174,
    ] {
        let plot = PlotId::new(i);
        let feature = w.state().board().feature(plot);
        assert_eq!(
            feature,
            if i == 2748 {
                Feature::None
            } else {
                Feature::Woods
            }
        );
        w.plant_forest(plot);
        if feature == Feature::None {
            w.set_feature(plot, feature);
        }
    }
    for (c, city) in cities {
        let center = w.state().cities().get(city).unwrap().districts[0];
        for t in c["districts"].as_array().unwrap() {
            let mut district = *w.state().districts().get(center).unwrap();
            let key = t["type"]
                .as_str()
                .unwrap()
                .trim_start_matches("DISTRICT_")
                .to_ascii_lowercase();
            let key = if key == "theater" {
                "theater_square"
            } else {
                &key
            };
            district.kind = r
                .districts
                .iter()
                .find(|k| k.key == key)
                .unwrap_or_else(|| panic!("{key}"))
                .kind;
            district.plot = PlotId::new(num(&t["plot"]));
            if !r.district(district.kind).defensible {
                district.hp = 0;
                district.max_hp = 0;
            }
            district.completed = t["complete"].as_bool().unwrap();
            w.insert_district(district);
        }
        for t in c["wonders"].as_array().unwrap() {
            let key = t["type"]
                .as_str()
                .unwrap()
                .trim_start_matches("BUILDING_")
                .to_ascii_lowercase();
            let kind = r
                .wonders
                .iter()
                .find(|k| k.key == key)
                .unwrap_or_else(|| panic!("{key}"))
                .kind;
            w.complete_wonder(kind, city, PlotId::new(num(&t["plot"])));
        }
        use GovernorPromotion::*;
        let (governor, promotions): (_, &[GovernorPromotion]) = match num(&c["id"]) {
            327684 => (GovernorKind::Magnus, &[]),
            65536 => (
                GovernorKind::Pingala,
                &[Connoisseur, Researcher, Grants, Curator],
            ),
            720906 => (
                GovernorKind::Liang,
                &[ZoningCommissioner, ReinforcedMaterials, ParksAndRecreation],
            ),
            851980 => (
                GovernorKind::Reyna,
                &[
                    Harbormaster,
                    ForestryManagement,
                    TaxCollector,
                    Contractor,
                    RenewableEnergy,
                ],
            ),
            _ => continue,
        };
        w.edit_governors(actor, |gov, posts| {
            posts[governor as usize] = city;
            gov.earned[governor as usize] = promotions.iter().fold(1, |mask, p| mask | p.bit());
            gov.sites
                .push((governor, city, governor.turns_to_establish()));
        });
    }
    (state, mountains)
}

fn final_map(d: &Value) -> GameState {
    let r = stock_rules();
    let (mut state, mountains) = before_parks(d);
    let ps = d["end"]["plots"].as_array().unwrap();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let north = |base: u32| PlotId::new(base + 2 * num(&d["end"]["width"]));
    // At the finish the first park already exists. In its absence the
    // higher-Appeal site with base 3000 would now take precedence.
    let mut control = state.clone();
    let mut w = control.world_mut(&mut context);
    let unit = spawn_unit(&mut w, actor, UnitKind::Naturalist, PlotId::new(2917), None);
    assert!(parks::prepare(r, w.state(), actor, unit, north(2917)).is_none());
    w.move_unit(unit, PlotId::new(3084));
    assert!(parks::prepare(r, w.state(), actor, unit, north(3000)).is_some());
    let plots = parks::site(&state, north(2917)).unwrap();
    let city = state.board().city_owner(plots[3]).unwrap();
    state.world_mut(&mut context).create_park(Park {
        founder: actor,
        city,
        plots,
    });
    for base in [3163, 3658, 2997, 3334, 3327, 3751, 3822, 3669] {
        let north = north(base);
        let tile = parks::site(&state, north)
            .unwrap()
            .into_iter()
            .find(|&q| state.board().is_passable_land(q))
            .unwrap();
        let naturalist = spawn_unit(
            &mut state.world_with_rules(r, &mut context),
            actor,
            UnitKind::Naturalist,
            tile,
            None,
        );
        let mut sim = Simulator::from_parts(Arc::clone(r), state).with_runtime_verification(true);
        sim.execute(
            actor,
            Command::Culture(CultureOrder::CreatePark { naturalist, north }),
        )
        .unwrap_or_else(|e| panic!("base {base}: {e:?}"));
        state = sim.state;
        assert!(state.units().get(naturalist).is_none());
    }
    let expected = |q: PlotId| ps[q.index()]["saved_appeal"].as_i64().unwrap() as i32;
    assert_eq!(mountains.len(), 68);
    assert_eq!(mountains.iter().filter(|&&q| expected(q) == 7).count(), 39);
    assert_eq!(state.parks().len(), 9);
    let mut counts = [0; 2];
    let mut differences = vec![];
    for (i, t) in ps.iter().enumerate().filter(|(_, t)| t["o"] == 0) {
        let q = PlotId::new(i as _);
        counts[usize::from(t["w"] == true)] += 1;
        let actual = parks::appeal(r, &state, q);
        if actual != expected(q) {
            differences.push((i, actual, expected(q)));
        }
    }
    assert_eq!(counts, [381, 22]);
    assert!(
        differences.is_empty(),
        "(plot, actual, saved) {differences:?}"
    );
    let mut total = 0;
    for park in state.parks() {
        let value = parks::tourism(r, &state, park, parks::appeal);
        assert_eq!(value, park.plots.into_iter().map(expected).sum::<i32>());
        total += value;
    }
    assert_eq!(total, 248);
    state
}

fn tourism_controls(d: &Value, mut state: GameState) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Supply Flight, one global +25% bonus and Information-era Potala
    // tourism. These controls don't establish the exact research path.
    let p = w.player_mut(actor).unwrap();
    p.techs.insert(TechKind::Flight.index());
    p.techs.insert(TechKind::Computers.index());
    p.era = c6_rules::Era::Information;
    let check = |s: &GameState, center, first, last, expected| {
        let (id, _) = s.city_at_plot(PlotId::new(center)).unwrap();
        let entity = d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["owner"] == 0 && e["plot"] == center)
            .unwrap();
        assert_eq!(
            culture::city_tourism_per_turn(r, s, id),
            Some(expected),
            "center {center}"
        );
        for turn in first..=last {
            assert_eq!(
                entity["Tourism"][format!("{turn}")],
                expected,
                "center {center}, turn {turn}"
            );
        }
    };
    check(w.state(), 3991, 194, 203, 32); // Park 3822 alone.
    check(w.state(), 2916, 197, 203, 48); // Park 26, Potala 6, inner resort 7.
    check(w.state(), 4169, 195, 203, 10); // Mine 2 and resort 6 round together.
    culture::settle_tourism(&mut w, actor);
    let rows = &w.state().players().get(actor).unwrap().tourism.locations;
    let at = |i| {
        rows.iter()
            .find(|row| row.plot == PlotId::new(i))
            .map(|row| row.lifetime)
    };
    // Plot records round separately. Resort 3087 is outside radius three.
    assert_eq!((at(4255), at(4002)), (Some(2), Some(7)));
    assert_eq!((at(3169), at(3087)), (Some(8), None));
    w.set_improvement(PlotId::new(4002), ImprovementKind::NONE);
    check(w.state(), 4169, 194, 194, 2);
}

#[test]
fn flight_mine_tourism_uses_plot_culture_and_records_zero() {
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mine = PlotId::new(41);
    let bare = PlotId::new(39);
    for plot in [mine, bare] {
        w.set_terrain(plot, Terrain::Grassland, true);
        w.set_improvement(plot, ImprovementKind::Mine);
    }
    for i in [31, 32, 42, 49, 50] {
        w.set_feature(PlotId::new(i), Feature::Woods);
    }
    assert!(parks::appeal(r, w.state(), mine) >= 4);
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), city), Some(0));
    culture::settle_tourism(&mut w, actor);
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .tourism
            .locations
            .is_empty()
    );
    w.player_mut(actor)
        .unwrap()
        .techs
        .insert(TechKind::Flight.index());
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), city), Some(2));
    culture::settle_tourism(&mut w, actor);
    let rows = &w.state().players().get(actor).unwrap().tourism.locations;
    assert_eq!(rows.len(), 2);
    for (plot, amount) in [(mine, 2), (bare, 0)] {
        assert!(
            rows.iter()
                .any(|row| row.plot == plot && row.lifetime == amount)
        );
    }
}

#[path = "alerts_228.rs"]
mod alerts_228;
#[path = "collections_228.rs"]
mod collections_228;
#[path = "engineer_228.rs"]
mod engineer_228;
#[path = "identity_228.rs"]
mod identity_228;

fn grassland_city() -> (GameState, PlayerId, c6_core::CityId) {
    let r = stock_rules();
    let board = Board::new(9, 9, false, Terrain::Grassland);
    let mut state = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        81,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    w.player_mut(actor).unwrap().leader = Some(Leader::BullMoose);
    let center = PlotId::new(40);
    let city =
        crate::lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, center, String::new());
    (state, actor, city)
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_park_history_and_industrialization() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let (mut state, _) = before_parks(&d);
    let actor = PlayerId::new(0);
    let radio = r.boosts.as_ref().unwrap().park;
    let mut context = crate::SimRuntime::setup();
    for (index, plot) in d["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if plot["r"] == "RESOURCE_COAL" {
            state
                .world_mut(&mut context)
                .set_resource(PlotId::new(index as _), ResourceKind::Coal);
        }
    }
    let mut credit = None;
    let mut total = 0;
    // Hold the final terrain fixed. Supply a different assignment for
    // one plot to suppress the higher ranked 3000 until 2917 exists.
    let rival = PlotId::new(3084);
    let original = state.board().city_owner(rival).unwrap();
    let capital = state.city_at_plot(PlotId::new(2912)).unwrap().0;
    state
        .world_mut(&mut context)
        .transfer_territory(capital, rival);
    for row in d["park_history"].as_array().unwrap() {
        let turn = num(&row[0]);
        let base = num(&row[1]);
        let mut w = state.world_mut(&mut context);
        if turn == 149 {
            w.set_turn(147);
            industrialization(&mut w, actor);
        }
        if turn == 179 {
            w.set_turn(178);
            crate::progression::grant_technology(&mut w, actor, radio);
        }
        w.set_turn(turn);
        let north = PlotId::new(base + 2 * num(&d["end"]["width"]));
        let tile = parks::site(w.state(), north)
            .unwrap()
            .into_iter()
            .find(|&p| w.state().board().is_passable_land(p))
            .unwrap();
        let naturalist = spawn_unit(&mut w, actor, UnitKind::Naturalist, tile, None);
        let before = w.state().players().get(actor).unwrap().ages.era_score;
        // Isolate park points from discovery on initial sight reconciliation.
        let site = parks::prepare(r, w.state(), actor, naturalist, north)
            .unwrap_or_else(|| panic!("turn {turn}, base {base}"));
        parks::apply(&mut w, actor, naturalist, site);
        assert!(w.state().units().get(naturalist).is_none());
        assert_eq!(state.parks().last().unwrap().plots[3], PlotId::new(base));
        let player = state.players().get(actor).unwrap();
        assert_eq!(player.ages.era_score - before, num(&row[2]));
        total += num(&row[2]);
        assert!(player.tech_boosts.contains(radio.index()));
        if turn < 178 {
            let progress = player.tech_progress_precise(radio.index());
            assert!(progress > 0);
            assert_eq!(*credit.get_or_insert(progress), progress);
        }
        if base == 2917 {
            state
                .world_mut(&mut context)
                .transfer_territory(original, rival);
        }
    }
    assert_eq!((state.parks().len(), total), (9, 28));
}

fn industrialization(w: &mut crate::WorldMut<'_>, actor: PlayerId) {
    let r = stock_rules();
    let yields = |s: &GameState, p| crate::economy::plot_yields(r, s, p, Some(actor));
    let b = w.state().board();
    let plots = (0..b.plot_count())
        .map(|i| PlotId::new(i as _))
        .filter(|&p| b.owner(p) == Some(actor))
        .map(|p| (p, yields(w.state(), p)))
        .collect::<Vec<_>>();
    let tech = r.resource(ResourceKind::Coal).reveal_tech.unwrap();
    crate::progression::grant_technology(w, actor, tech);
    let b = w.state().board();
    let mut counts = [0; 4];
    for (p, mut expected) in plots {
        let mine = b.improvement(p) == Some(ImprovementKind::Mine) && !b.is_improvement_pillaged(p);
        let coal = b.resource(p) == Some(ResourceKind::Coal);
        let production = usize::from(mine) + 2 * usize::from(coal);
        counts[production] += 1;
        expected.production += production as i32 * 100;
        assert_eq!(yields(w.state(), p), expected, "plot {p:?}");
    }
    assert_eq!(counts, [384, 13, 2, 4]);
}
