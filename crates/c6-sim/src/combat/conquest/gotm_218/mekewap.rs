use super::*;
use crate::economy::actions::{apply_pillage, prepare_pillage};
use c6_core::Yields;
use c6_core::{ResourceKind, TechKind, UnitKind};
use c6_rules::{Feature, PlunderKind};

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_cree_sites() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let sites: Vec<_> = d["end"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, row)| row["im"] == "IMPROVEMENT_MEKEWAP")
        .map(|(i, row)| {
            assert_eq!(row["saved_owner"], 4);
            assert!(d["start"]["plots"][i]["im"].is_null());
            (i, row["p"].as_bool().unwrap())
        })
        .collect();
    assert_eq!(sites, [(1107, true), (1362, false)]);
    for (site, resource) in [
        (1024, "RESOURCE_TEA"),
        (1106, "RESOURCE_URANIUM"),
        (1278, "RESOURCE_WHEAT"),
        (1445, "RESOURCE_HORSES"),
    ] {
        for board in ["start", "end"] {
            assert_eq!(d[board]["plots"][site]["r"], resource);
        }
    }
    assert_eq!(d["end"]["plots"][1024]["im"], "IMPROVEMENT_INDUSTRY");
    assert_eq!(d["end"]["plots"][1024]["p"], true);
    assert_eq!(d["end"]["plots"][1107]["t"], "TERRAIN_PLAINS");
    assert_eq!(d["end"]["plots"][1362]["t"], "TERRAIN_GRASS");
    assert!(
        d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["plot"] == 1193 && c["owner"] == 4 && c["Population"]["147"] == 10)
    );
    assert_eq!(
        d["cities"][0]["built"]["BuildingsBuiltByType"]["BUILDING_GOV_FAITH"],
        1
    );
    exercise_sites();
}

#[test]
fn gotm_218_mekewap_placement_progress_and_raid() {
    exercise_sites();
}

fn exercise_sites() {
    let rules = super::industries::enabled();
    let r = &*rules;
    let kind = r
        .available_improvements()
        .find(|i| i.key == "mekewap")
        .unwrap()
        .kind;
    let tea = r.resources.iter().find(|i| i.key == "tea").unwrap().kind;
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_with_rules(r, &mut context);
    // Stand-in seat for the Cree. Only their surviving city and the
    // Indonesian capital are needed. Technology and sight are controls.
    let [indonesia, cree] = [PlayerId::new(0), PlayerId::new(1)];
    let found = |w: &mut crate::WorldMut<'_>, owner, plot| {
        lifecycle::apply_found_city(w, owner, UnitId::NONE, PlotId::new(plot), String::new())
    };
    let capital = found(&mut w, indonesia, 3733);
    let city = found(&mut w, cree, 1193);
    let [west, east, industry, wheat, uranium] = [1107, 1362, 1024, 1278, 1106].map(PlotId::new);
    for site in [west, east, industry] {
        if w.state().board().city_owner(site).is_none() {
            w.claim_plot_for_city(city, site);
        }
    }
    w.set_terrain(west, Terrain::Plains, false);
    w.set_resource(industry, tea);
    w.set_improvement(industry, r.industry.as_ref().unwrap().kind);
    w.damage_improvement(industry);
    w.set_resource(uranium, ResourceKind::Uranium);
    w.set_resource(wheat, ResourceKind::Wheat);
    w.set_resource(PlotId::new(1445), ResourceKind::Horses);
    let base = |s: &GameState| economy::city_housing(r, s, city);
    let initial = base(w.state());
    let site = |s: &GameState, p| economy::improvement_site(r, s, cree, p, kind);
    let reveal = |w: &mut crate::WorldMut<'_>, p: PlotId| {
        let m = crate::visibility::snapshot_plot_for_player(r, w.state(), cree, p);
        w.update_player_sight(cree, |player, _, _| {
            player.discovered.insert(p.index());
            player.remembered[p.index()] = m;
        });
    };
    reveal(&mut w, industry);
    w.player_mut(cree)
        .unwrap()
        .set_leader(Some(Leader::Poundmaker));
    assert!(site(w.state(), west).is_err());
    w.player_mut(cree).unwrap().complete_tech(TechKind::Pottery);
    w.player_mut(cree)
        .unwrap()
        .set_leader(Some(Leader::Gitarja));
    assert!(site(w.state(), west).is_err());
    w.player_mut(cree)
        .unwrap()
        .set_leader(Some(Leader::Poundmaker));
    reveal(&mut w, wheat);
    w.set_feature(east, Feature::Woods);
    assert!(site(w.state(), east).is_err());
    w.set_feature(east, Feature::None);
    for p in [west, east] {
        let builder = world::spawn_unit(&mut w, cree, UnitKind::Builder, p, None);
        let site = economy::can_build_improvement(r, w.state(), cree, builder, kind).unwrap();
        economy::apply_build_improvement(&mut w, builder, site, kind);
    }
    let output = |s: &GameState, p| economy::yields::developed_yields(r, s, p, cree);
    assert_eq!(base(w.state()), initial + 2);
    assert_eq!(output(w.state(), west), Yields::whole(0, 1, 1, 0, 0, 0));
    assert_eq!(output(w.state(), east), Yields::whole(0, 1, 0, 0, 0, 0));
    w.player_mut(cree)
        .unwrap()
        .complete_civic(c6_core::CivicKind::CivilService);
    w.player_mut(cree)
        .unwrap()
        .complete_tech(TechKind::Cartography);
    assert_eq!(base(w.state()), initial + 4);
    assert_eq!(output(w.state(), west), Yields::whole(0, 2, 3, 0, 0, 0));
    // A second luxury adds the Cartography yield only. It need not be
    // improved or owned. Three bonus resources give one Food until Conservation.
    let extra = PlotId::new(1108);
    w.set_resource(extra, tea);
    reveal(&mut w, extra);
    assert_eq!(output(w.state(), west).gold, 500);
    for p in [1361, 1363].map(PlotId::new) {
        w.set_resource(p, ResourceKind::Wheat);
        reveal(&mut w, p);
    }
    assert_eq!(output(w.state(), east).food, 100);
    w.player_mut(cree)
        .unwrap()
        .complete_civic(r.forest_planting.unwrap());
    assert_eq!(output(w.state(), east).food, 300);
    // The pillager, date and cause of the damage are unknown. Exercise
    // the saved Raid policy and Chapel with a wounded stand-in.
    w.set_war(indonesia, cree, true);
    let chapel = r
        .available_buildings()
        .find(|b| b.key == "gov_faith")
        .unwrap()
        .kind;
    w.add_city_building(capital, chapel);
    let raid = r.policies.iter().find(|p| p.key == "raid").unwrap().kind;
    w.player_mut(indonesia)
        .unwrap()
        .active_policies_mut()
        .push(raid);
    let unit = world::spawn_unit(&mut w, indonesia, UnitKind::Warrior, west, None);
    w.edit_unit(unit, |u| u.hp = 10);
    let plan = prepare_pillage(r, w.state(), indonesia, unit).unwrap();
    assert_eq!(
        (plan.plunder, plan.amount, plan.bonus_faith),
        (PlunderKind::Heal, 75, 15)
    );
    let before = w.state().players().get(indonesia).unwrap().faith;
    apply_pillage(&mut w, indonesia, plan);
    assert_eq!(
        w.state().players().get(indonesia).unwrap().faith - before,
        1500
    );
    assert_eq!(w.state().units().get(unit).unwrap().hp, 85);
    assert_eq!(base(w.state()), initial + 2);
    assert_eq!(output(w.state(), west), Yields::ZERO);
    w.set_improvement_pillaged(west, false);
    assert_eq!(base(w.state()), initial + 4);
    assert_eq!(output(w.state(), west).gold, 500);
}
