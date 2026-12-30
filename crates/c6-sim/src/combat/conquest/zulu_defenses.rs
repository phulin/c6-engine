use crate::state::{Board, GameState, Player, PlayerKind, ProductionItem};
use crate::{
    combat::strikes::{self, Site},
    economy, lifecycle, traits, world,
};
use c6_core::{DistrictKind, UnitKind};
use c6_core::{PlayerId, PlotId};
use c6_rules::{Leader, Terrain, stock_rules};
use serde_json::Value;

#[test]
#[ignore = "requires C6_GOTM_222_DISTRICTS from districts_222.py"]
fn gotm_222_last_urban_capture() {
    let districts: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222_DISTRICTS").unwrap()).unwrap(),
    )
    .unwrap();
    for (plot, cost) in [("1654", 80), ("1659", 160), ("2530", 176)] {
        assert_eq!(districts[plot]["cost"], cost);
    }
    for (plot, inner, outer) in [("2532", 80, 400), ("2602", 100, 400), ("2530", 0, 0)] {
        let record = &districts[plot];
        assert_eq!(record["garrison_damage"], inner);
        assert_eq!(record["outer_damage"], outer);
        assert_eq!(record["strikes"], 1);
        assert_eq!(record["last_hit"], -100);
    }
    capture(false);
}

#[test]
fn urban_transfer_restores_before_damage_but_turn_refresh_requires_intact_defenses() {
    capture(false);
    capture(true);
}

fn capture(breached_camp: bool) {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [owner, defender] = [0, 1].map(|_| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            74 * 46,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ))
    });
    let leader = r.leader(Some(Leader::Shaka)).unwrap();
    traits::initialize(&mut w, owner, leader);
    for player in [owner, defender] {
        w.player_mut(player)
            .unwrap()
            .techs
            .insert(r.urban_defenses.unwrap().0.index());
    }
    let center = PlotId::new(2602);
    let camp = PlotId::new(2530);
    let settler = world::spawn_unit(&mut w, defender, UnitKind::Settler, center, None);
    let city = lifecycle::apply_found_city(&mut w, defender, settler, center, String::new());
    w.claim_plot_for_city(city, camp);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Encampment,
            plot: camp,
        },
    );
    let fort = w.state().board().district(camp).unwrap();
    w.set_turn(211);
    w.set_war(owner, defender, true);
    // The old shot counters, attacker and price are supplied controls.
    w.edit_city(city, |c| {
        c.hp = 0;
        c.outer_hp = 0;
        c.strikes_remaining = 0;
    });
    w.edit_district(fort, |d| {
        d.construction_cost = 176;
        d.strikes_remaining = 0;
        if breached_camp {
            d.outer_hp = 0;
        }
    });
    let unit = world::spawn_unit(&mut w, owner, UnitKind::Warrior, PlotId::new(2603), None);
    assert_eq!(super::take_city(&mut w, unit, city), Some(city));
    let bytes = serde_json::to_vec(w.state()).unwrap();
    let mut s: GameState = serde_json::from_slice(&bytes).unwrap();
    let mut w = s.world_mut(&mut context);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(
        (c.hp, c.outer_max_hp, c.outer_hp, c.strikes_remaining),
        (100, 400, 0, 1)
    );
    let d = w.state().districts().get(fort).unwrap();
    assert_eq!(d.kind, leader.district(DistrictKind::Encampment));
    assert_eq!(
        (d.construction_cost, d.strikes_remaining, d.outer_hp),
        (176, 1, if breached_camp { 0 } else { 400 })
    );
    let ready = |s: &GameState, site| strikes::origin(r, s, owner, site).is_some();
    assert!(!ready(w.state(), Site::City(city)));
    assert_eq!(ready(w.state(), Site::District(fort)), !breached_camp);
    // Repair restores access to the saved shot. Ordinary turn refresh
    // cannot replenish a spent shot at a site with zero outer HP.
    if breached_camp {
        w.edit_district(fort, |d| d.strikes_remaining = 0);
    }
    strikes::restore(&mut w, city);
    let repair = r
        .available_projects()
        .find(|p| p.repair_outer_defenses)
        .unwrap()
        .kind;
    let item = ProductionItem::Project(repair);
    let cost = 4000; // 400 damage at ten HP per Production.
    let order = crate::state::ProductionOrder {
        item,
        cost,
        progress: 0,
        fraction: 0,
    };
    economy::queue::place_request(&mut w, city, order, false, None);
    assert_eq!(economy::credit_production(&mut w, city, 100), None);
    assert_eq!(w.state().cities().get(city).unwrap().outer_hp, 10);
    assert!(ready(w.state(), Site::City(city)));
    assert_eq!(ready(w.state(), Site::District(fort)), !breached_camp);
}
