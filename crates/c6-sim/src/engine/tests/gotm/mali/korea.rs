//! Seat 5. observations_226.py checks definition indices and dates in the ledger.
use super::*;
use crate::{progression, world::spawn_unit};
use c6_core::{DistrictKind, UnitKind};
use c6_state::{MomentKey, WorldMut};

fn korea(w: &mut WorldMut<'_>, actor: PlayerId, leader: Leader) -> (DistrictKind, UnitKind) {
    let (r, i) = stock_rules();
    let l = r.leader(Some(leader)).unwrap();
    let district = l.district(i.campus);
    let cannon = r.unit(i.crossbowman).upgrade_to.unwrap();
    let unit = l.unit(cannon);
    let mut p = w.player_mut(actor).unwrap();
    p.set_leader(Some(leader));
    p.unique_units_mut().insert(unit.index());
    p.unique_districts_mut().insert(district.index());
    (district, unit)
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_sejong_seowon_and_hwacha() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let owner = PlayerId::new(5);
    let (district, unit) = korea(&mut w, owner, Leader::Sejong);
    assert_eq!(r.district(district).collection_index, 22);
    assert_eq!(r.unit(unit).collection_index, 106);
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(Difficulty::Deity));
    let mut found = |turn, plot| {
        w.set_turn(turn);
        let plot = PlotId::new(plot);
        let settler = spawn_unit(r, &mut w, owner, i.settler, plot, None);
        crate::lifecycle::apply_found_city(r, i, &mut w, owner, settler, plot, String::new())
    };
    found(1, 1989);
    let city = found(4, 2154);
    let record = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["owner"] == 5 && v["plot"] == 2154)
        .unwrap();
    let plot = PlotId::new(1985);
    // Two more owned plots isolate the improvement bonuses without
    // assuming that either improvement existed on the completion turn.
    for site in [1984, 1985, 1986] {
        assert_eq!(pair["end"]["plots"][site]["saved_owner"], 5);
        w.claim_plot_for_city(city, PlotId::new(site as u32));
    }
    w.player_mut(owner).unwrap().insert_tech(i.mining);
    w.player_mut(owner).unwrap().insert_tech(i.writing);
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    // Hold one amenity constant. A pillage is a possible explanation for
    // the fall on T38. The summary records neither its cause nor the attacker.
    for turn in 28..=40 {
        w.set_turn(turn);
        let t = turn.to_string();
        w.edit_city(city, |c| {
            c.population = num(&record["Population"][&t]) as u16;
            c.luxury_amenities = 1;
        });
        if turn == 38 {
            let id = w.state().board().district(plot).unwrap();
            w.edit_district(id, |d| d.pillaged = true);
        }
        assert_eq!(
            record["Science"][&t],
            economy::city_output_whole(r, w.state(), city)[3],
            "T{turn}"
        );
        if turn == 28 {
            let item = ProductionItem::District {
                kind: district,
                plot,
            };
            economy::can_produce(r, w.state(), city, item).unwrap();
            let before = score(w.state());
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, &mut w, &rt, city, item);
            assert_eq!(score(w.state()), before + 4);
            assert!(
                w.state()
                    .history()
                    .contains(&(owner, MomentKey::UniqueDistrict(district)))
            );
            assert_eq!(
                economy::district_adjacency_yields(r, w.state(), district, plot).science,
                400
            );
            let farm = economy::improvement_adjacency(
                r,
                w.state(),
                PlotId::new(1986),
                r.improvement(i.farm),
            );
            let mine = economy::improvement_adjacency(
                r,
                w.state(),
                PlotId::new(1984),
                r.improvement(i.mine),
            );
            assert_eq!((farm.food, mine.science), (100, 100));
        }
    }
    for (turn, index) in [
        (40, 18),
        (60, 67),
        (81, 26),
        (125, 36),
        (179, 44),
        (211, 51),
        (227, 59),
    ] {
        if turn == 125 {
            w.set_turn(109);
            // Supply the prerequisite and a spawn location independently.
            w.player_mut(owner).unwrap().insert_tech(i.gunpowder);
            let before = score(w.state());
            let id = spawn_unit(r, &mut w, owner, unit, PlotId::new(2154), None);
            progression::unit_created(r, &mut w, id);
            assert_eq!(score(w.state()), before + 4);
            assert!(
                w.state()
                    .history()
                    .contains(&(owner, MomentKey::UniqueUnit(unit)))
            );
        }
        w.set_turn(turn);
        let tech = r
            .techs
            .iter()
            .find(|d| d.collection_index == index)
            .unwrap();
        let before = w.state().players().get(owner).unwrap().culture_overflow;
        progression::grant_technology(r, &mut w, owner, tech.kind);
        let rate = economy::treasury::budget(r, i, w.state(), owner, |_, _| {})
            .total
            .science;
        let after = w.state().players().get(owner).unwrap().culture_overflow;
        assert_eq!(after - before, (rate * 2 / 256) as i32 * 100, "T{turn}");
    }
}

#[test]
fn gotm_226_sejong_first_tech_uses_live_fractional_science() {
    let (r, i) = stock_rules();
    let owner = PlayerId::new(0);
    for leader in [Leader::Sejong, Leader::Seondeok] {
        let (mut s, city) = synthetic_capital();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        korea(&mut w, owner, leader);
        w.edit_city(city, |c| c.luxury_amenities = 1);
        let rate = economy::treasury::science_rate_q8(r, w.state(), owner);
        assert!(rate % 256 >= 128, "{rate}");
        let grant = if leader == Leader::Sejong {
            (rate * 2 / 256) as i32 * 100
        } else {
            0
        };
        let mut p = w.player_mut(owner).unwrap();
        p.set_current_civic(Some(i.c_code_of_laws));
        p.set_current_tech(Some(i.machinery));
        progression::grant_technology(r, &mut w, owner, i.mining);
        assert_eq!(
            w.state().players().get(owner).unwrap().civic_progress[i.c_code_of_laws.index()],
            0
        );
        progression::credit_science(r, &mut w, owner, 50000);
        assert_eq!(
            w.state().players().get(owner).unwrap().civic_progress[i.c_code_of_laws.index()],
            grant
        );
        // An older era's group can trigger later, even with the player already ahead.
        for k in [i.iron_working, i.construction] {
            progression::grant_technology(r, &mut w, owner, k);
            assert_eq!(
                w.state().players().get(owner).unwrap().civic_progress[i.c_code_of_laws.index()],
                grant * 2
            );
        }
        w.player_mut(owner).unwrap().set_current_civic(None);
        for d in r
            .techs
            .iter()
            .filter(|d| d.era == c6_rules::Era::Future)
            .rev()
        {
            progression::grant_technology(r, &mut w, owner, d.kind);
            let expected = if d.repeatable { 0 } else { grant };
            assert_eq!(
                w.state().players().get(owner).unwrap().culture_overflow,
                expected
            );
        }
    }
}

#[test]
fn gotm_226_hwacha_field_setup_and_replacement() {
    let (r, i) = stock_rules();
    let (mut s, city) = synthetic_capital();
    let owner = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (_, kind) = korea(&mut w, owner, Leader::Sejong);
    let item = ProductionItem::Unit(kind);
    assert!(economy::can_produce(r, w.state(), city, item).is_err());
    w.player_mut(owner).unwrap().insert_tech(i.gunpowder);
    economy::can_produce(r, w.state(), city, item).unwrap();
    let p = w.state().players().get(owner).unwrap();
    assert_eq!(economy::available_upgrade(r, p, i.crossbowman), Some(kind));
    assert!(!economy::trainable_unit_type(
        r,
        p,
        r.unit(i.crossbowman).upgrade_to.unwrap()
    ));
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, item);
    let id = w.state().players().get(owner).unwrap().units[0];
    let unit = w.state().units().get(id).unwrap();
    assert_eq!(unit.kind, kind);
    let d = r.unit(kind);
    assert_eq!(
        (d.melee, d.ranged, d.range, d.cost, d.maintenance),
        (45, 60, 2, 250, 3)
    );
    combat::check_attack_readiness(r, w.state(), unit, AttackMode::Ranged).unwrap();
    w.edit_unit(id, |u| u.movement = MovementPoints::from_whole(1));
    let unit = w.state().units().get(id).unwrap();
    assert!(combat::check_attack_readiness(r, w.state(), unit, AttackMode::Ranged).is_err());
    w.player_mut(owner)
        .unwrap()
        .insert_tech(d.obsolete_tech.unwrap());
    assert!(economy::can_produce(r, w.state(), city, item).is_err());
    assert_eq!(
        economy::available_upgrade(r, w.state().players().get(owner).unwrap(), kind),
        d.upgrade_to
    );
}
