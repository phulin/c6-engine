//! One compatible sequence. Only the grant references, strike dates,
//! first Oil moment, closing unit records and counters are observations.
use super::*;
use crate::combat::formations;
use c6_core::ResourceKind;
use c6_rules::{MilitaryFormation::*, villages::Category};

fn sweep(w: &mut WorldMut<'_>) {
    let mut pass = w.state().players().get(A).unwrap().unit_turn_end();
    while pass.next_instance(w.state()).is_some() {}
    w.finish_unit_turn(pass);
}

fn merge(w: &mut WorldMut<'_>, primary: UnitId, other: UnitId) {
    let r = stock_rules();
    let plan = formations::prepare(r, w.state(), A, primary, other).unwrap();
    assert_eq!(formations::begin_merge(w, plan), Default::default());
    formations::finish_merge(w, plan);
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_meteor_tank_and_knight_upgrades() {
    let pair = pair();
    assert_eq!(
        pair["meteor_sites"],
        serde_json::json!([[77, 4173], [145, 1077]])
    );
    assert_eq!(
        pair["goody_draws"],
        serde_json::json!([1, 2, 1, 2, 0, 1, 3, 2])
    );
    assert_eq!(
        pair["meteor_grant"],
        serde_json::json!([7308, 7311, 4587549, 824, 7077925])
    );
    let r = stock_rules();
    let kind = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
    let tank = kind("tank");
    let composites = r.unit(kind("modern_armor")).prereq_tech.unwrap();
    let oil = pair["gaul_moments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| {
            m["kind"] == "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC_IN_WORLD"
                && m["extra"][0][1] == r.unit(tank).collection_index
        })
        .unwrap();
    assert_eq!(oil["turn"], 182);
    assert_eq!(pair["turns"][181]["stats"]["GoodyHutsPopped"], 1);
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = PlotId::new(num(&pair["meteor_sites"][1][1]));
    let center = PlotId::new(num(&pair["meteor_grant"][3]));
    w.set_turn(145);
    w.place_meteor(site);
    w.set_turn(165);
    let city = crate::lifecycle::apply_found_city(&mut w, A, UnitId::NONE, center, String::new());
    let p = w.player_mut(A).unwrap();
    p.set_gold(500_000);
    for d in &r.civics {
        if d.unlocks_formation.is_some() {
            p.civics.insert(d.kind.index());
        }
    }
    let mut knights = [UnitId::NONE; 2];
    for (n, slot) in knights.iter_mut().enumerate() {
        *slot =
            economy::construction::grant_formation(&mut w, city, c6_core::UnitKind::Knight, Single)
                .unwrap();
        w.move_unit(*slot, PlotId::new([823, 825][n]));
    }
    w.set_turn(182);
    for key in ["cuirassier", "tank"] {
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(r.unit(kind(key)).prereq_tech.unwrap().index());
    }
    let trigger = crate::world::spawn_unit(&mut w, A, kind("gaul_gaesatae"), site, None);
    let before = w.state().players().get(A).unwrap().ages.era_score;
    assert!(crate::world::activate_site(&mut w, site, Some(trigger)));
    let p = w.state().players().get(A).unwrap();
    assert_eq!(oil["score"], p.ages.era_score - before);
    assert_eq!(p.village_history.count(Category::Meteor), 1);
    assert_eq!(p.strategic_amount(ResourceKind::Oil), 0);
    let (gift, u) = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == tank)
        .unwrap();
    assert_eq!((u.plot, u.formation), (center, Single));
    assert!(w.state().unit_grants(gift).ignore_resource_maintenance);

    // With both Knights upgraded in one turn, the first can already
    // have reinforced the gift when the second creation fires.
    w.player_mut(A).unwrap().strategic_stock[ResourceKind::Oil.index()] = 2;
    let upgrade = |w: &mut WorldMut<'_>, id| {
        let plan = economy::actions::prepare_upgrade(r, w.state(), A, id).unwrap();
        assert_eq!(
            (plan.next_kind, plan.resource),
            (tank, Some((ResourceKind::Oil, 1)))
        );
        economy::actions::apply_upgrade(w, A, plan)
    };
    let first = upgrade(&mut w, knights[0]);
    merge(&mut w, gift, first);
    assert!(
        !w.state()
            .players()
            .get(A)
            .unwrap()
            .tech_boosts
            .contains(composites.index())
    );
    let mut later = w.state().clone();
    let second = upgrade(&mut w, knights[1]);
    assert!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .tech_boosts
            .contains(composites.index())
    );
    sweep(&mut w);
    w.set_turn(183);
    w.edit_unit(gift, |u| u.movement = c6_core::MovementPoints::ONE);
    merge(&mut w, gift, second);
    sweep(&mut w);
    assert_eq!(w.state().units().get(gift).unwrap().formation, Army);
    assert!(w.state().unit_grants(gift).ignore_resource_maintenance);
    assert_eq!(
        pair["fuel_units"][1],
        serde_json::json!(["tank", 4237, 2, true])
    );
    economy::construction::grant_formation(&mut w, city, tank, Single).unwrap();
    let p = w.state().players().get(A).unwrap();
    for name in ["knight", "cuirassier", "tank"] {
        assert_eq!(
            pair["unit_counts"][name.to_uppercase()],
            p.unit_built_count(kind(name))
        );
    }
    assert_eq!(pair["totals"]["UnitsTrainedByType"]["UNIT_TANK"], 4);
    economy::power::military_upkeep(&mut w, A);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .resource_rate(ResourceKind::Oil)
            .units,
        1
    );

    let mut context = crate::SimRuntime::setup();
    let mut w = later.world_mut(&mut context);
    sweep(&mut w);
    w.set_turn(183);
    upgrade(&mut w, knights[1]);
    assert!(
        !w.state()
            .players()
            .get(A)
            .unwrap()
            .tech_boosts
            .contains(composites.index())
    );
}
