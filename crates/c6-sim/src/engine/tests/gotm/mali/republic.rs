//! GOTM 226 controlled orders after the T58 opening sample.
use super::*;
use crate::WorldMut;
use c6_core::{
    BuildingKind, CivicKind, GovernmentKind, ImprovementKind, PolicyKind, TechKind, UnitKind,
};
use c6_core::{CityId, DistrictKind};
use c6_rules::CityState;

const ACTOR: PlayerId = PlayerId::new(0);

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_republic() {
    controlled_growth(69);
}

// The save does not date envoys or identify these partners. Only the
// first envoy bonus of each supplied category enters the control.
fn envoy(w: &mut WorldMut<'_>, name: CityState) -> PlayerId {
    let r = stock_rules();
    let id = w.add_player(Player::new(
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
    w.player_mut(id).unwrap().city_state = Some(name);
    w.set_met(ACTOR, id);
    w.add_envoys(ACTOR, id, 1);
    id
}

pub(super) fn import(w: &mut WorldMut<'_>, source: PlotId) {
    use crate::state::diplomacy::{Deal, Terms};
    let mut terms = Terms::default();
    terms
        .request
        .resources
        .push((w.state().board().resource(source).unwrap(), 1));
    w.add_deal(Deal {
        from: ACTOR,
        to: PlayerId::new(1),
        terms,
        active: true,
        expires: w.state().turn() + 30,
    });
    economy::reconcile_resource_changes(w);
}

pub(super) fn district(
    pair: &Value,
    w: &mut WorldMut<'_>,
    id: CityId,
    n: usize,
    kind: DistrictKind,
    name: &str,
) {
    let plot = PlotId::new(n as u32);
    let owner = w.state().cities().get(id).unwrap().plot;
    let entry = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| num(&c["plot"]) == owner.index() as u32)
        .unwrap();
    assert!(
        entry["districts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["plot"] == n && d["type"] == name)
    );
    economy::complete_item(w, id, ProductionItem::District { kind, plot });
}

pub(super) fn hub() -> DistrictKind {
    let r = stock_rules();
    r.leader(Some(Leader::MansaMusa))
        .unwrap()
        .district(DistrictKind::CommercialHub)
}

// Completion during T64 production gives housing before growth.
pub(super) fn suguba(pair: &Value, w: &mut WorldMut<'_>, city: CityId) {
    district(pair, w, city, 2889, hub(), "DISTRICT_SUGUBA");
}

fn republic(pair: &Value, w: &mut WorldMut<'_>, home: CityId) {
    let r = stock_rules();
    let counts = &pair["totals"]["GovernmentInUseByType"];
    assert_eq!(counts["GOVERNMENT_CHIEFDOM"], 58);
    assert_eq!(counts["GOVERNMENT_CLASSICAL_REPUBLIC"], 69);
    assert_eq!(pair["turns"][57]["civics"], 5);
    assert_eq!(pair["turns"][58]["civics"], 6);
    assert_eq!(pair["turns"][58]["stats"]["Favor"], 1);
    let p = w.player_mut(ACTOR).unwrap();
    p.civics.insert(CivicKind::StateWorkforce.index());
    p.techs.insert(TechKind::Currency.index());
    p.techs.insert(TechKind::Writing.index());
    p.techs.insert(TechKind::AnimalHusbandry.index());
    // Supply undated changes from the end map, without assigning chop
    // production or dating the placement of each district.
    for n in [2891, 2975, 2976, 3060] {
        assert_eq!(pair["start"]["plots"][n]["f"], "FEATURE_FOREST");
        assert!(pair["end"]["plots"][n]["f"].is_null());
        w.set_feature(PlotId::new(n as u32), Feature::None);
    }
    for n in [2891, 3052, 2966] {
        assert_eq!(pair["end"]["plots"][n]["im"], "IMPROVEMENT_MINE");
        w.set_improvement(PlotId::new(n as u32), ImprovementKind::Mine);
    }
    envoy(w, CityState::Cahokia);
    district(
        pair,
        w,
        home,
        3058,
        DistrictKind::Government,
        "DISTRICT_GOVERNMENT",
    );
    district(pair, w, home, 2974, hub(), "DISTRICT_SUGUBA");
    assert_eq!(economy::city_net_amenities(r, w.state(), home), 2);
    let p = w.player_mut(ACTOR).unwrap();
    p.civics.insert(CivicKind::PoliticalPhilosophy.index());
    p.change_government(GovernmentKind::ClassicalRepublic, 58, None);
    p.active_policies_mut().push(PolicyKind::UrbanPlanning);
    recorded_policy(w, "diplomatic_league", None);
    assert_eq!(economy::city_net_amenities(r, w.state(), home), 3);
}

fn lock(w: &mut WorldMut<'_>, city: CityId, n: u32) {
    let r = stock_rules();
    let plot = PlotId::new(n);
    assert_eq!(
        economy::citizens::next_lock(r, w.state(), ACTOR, city, plot),
        Some(1)
    );
    economy::citizens::lock(w, city, plot, 1);
}

pub(super) fn orders(pair: &Value, w: &mut WorldMut<'_>, turn: u32, cities: &[CityId]) {
    let r = stock_rules();
    let home = cities[0];
    match turn {
        58 => republic(pair, w, home),
        59 => {
            // Earlier access to Copper and the two existing mines account for
            // the third city's 16 Gold without an extra food from wooded hills.
            assert_eq!(pair["start"]["plots"][3049]["r"], "RESOURCE_COPPER");
            crate::climate::coast::claim(w, cities[2], PlotId::new(3049));
            for n in [3049, 3052, 2966] {
                lock(w, cities[2], n);
            }
        }
        60 => {
            assert_eq!(pair["start"]["plots"][3145]["r"], "RESOURCE_DYES");
            assert_eq!(economy::city_net_amenities(r, w.state(), home), 2);
            import(w, PlotId::new(3145));
        }
        62 => economy::create_building(w, home, BuildingKind::Market),
        64 => economy::create_building(w, cities[1], BuildingKind::Market),
        66 => {
            assert_eq!(
                pair["graphs"]["GOVERNORTITLES"][3],
                serde_json::json!([66, 1.0])
            );
            assert_eq!(
                pair["cities"][0]["built"]["BuildingsBuiltByType"]["BUILDING_GOV_WIDE"],
                1
            );
            let hall = r
                .buildings
                .iter()
                .find(|b| b.key == "gov_wide")
                .unwrap()
                .kind;
            economy::complete_item(w, home, ProductionItem::Building(hall));
            w.promote_governor(ACTOR, c6_rules::GovernorPromotion::Connoisseur);
            envoy(w, CityState::Geneva);
            envoy(w, CityState::Jerusalem);
            // A new order, distinct from the Settler supplied for T66 founding.
            assert_eq!(economy::city_output_whole(r, w.state(), home)[1], 14);
            order(w, home, ProductionItem::Unit(UnitKind::Settler));
            assert_eq!(economy::city_output_whole(r, w.state(), home)[1], 10);
        }
        67 => lock(w, cities[1], 2889),
        68 => district(
            pair,
            w,
            cities[2],
            3135,
            DistrictKind::Campus,
            "DISTRICT_CAMPUS",
        ),
        _ => {}
    }
}

pub(super) fn honey(pair: &Value, w: &mut WorldMut<'_>, site: PlotId) {
    let r = stock_rules();
    assert_eq!(pair["end"]["plots"][3561]["im"], "IMPROVEMENT_CAMP");
    assert_eq!(pair["start"]["plots"][3561]["r"], "RESOURCE_HONEY");
    let honey = PlotId::new(3561);
    let builder = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Builder && u.plot == site)
        .unwrap()
        .0;
    w.move_unit(builder, honey);
    assert_eq!(
        economy::can_build_improvement(r, w.state(), ACTOR, builder, ImprovementKind::Camp),
        Ok(honey)
    );
    economy::apply_build_improvement(w, builder, honey, ImprovementKind::Camp);
}

#[test]
fn gotm_226_unit_yield_precedes_investment() {
    let r = stock_rules();
    let (mut s, city) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_city(city, |c| c.engineers.amenities = 2);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 3);
    let warrior = ProductionItem::Unit(UnitKind::Warrior);
    w.player_mut(ACTOR)
        .unwrap()
        .active_policies_mut()
        .push(PolicyKind::Agoge);
    // 3 base, Happy (+10%) and Mali (-30%) in the same attribute.
    assert_eq!(economy::production_yield(r, w.state(), city, warrior), 240);
    order(&mut w, city, warrior);
    let y = economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
    assert_eq!((y.production_q8, y.overflow_cap_q8), (615, 844));
    assert_eq!(
        economy::production_yield(
            r,
            w.state(),
            city,
            ProductionItem::Building(BuildingKind::Monument)
        ),
        329
    );
    // The harvest receives only Agoge. The next turn invests floor(615 * 1.5) ticks.
    economy::credit_production(&mut w, city, 100);
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].progress, 150);
    economy::settle_city_activation(&mut w, city);
    let q = w.state().cities().get(city).unwrap().queue[0];
    assert_eq!((q.progress, q.fraction), (510, 10));
}

#[test]
fn gotm_226_flower_power_uses_the_same_unit_yield_channel() {
    let r = stock_rules();
    let (mut s, city) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_city(city, |c| c.engineers.amenities = 2);
    let policy = r
        .policies
        .iter()
        .find(|p| p.key == "flower_power")
        .unwrap()
        .kind;
    w.player_mut(ACTOR)
        .unwrap()
        .active_policies_mut()
        .push(policy);
    let unit = ProductionItem::Unit(UnitKind::Warrior);
    // With both penalties the combined modifier clamps at -100%.
    assert_eq!(economy::production_yield(r, w.state(), city, unit), 0);
    w.player_mut(ACTOR).unwrap().leader = None;
    assert_eq!(economy::production_yield(r, w.state(), city, unit), 30);
}

mod jenne;
mod tawdenni;
