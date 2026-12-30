use super::*;
use c6_core::UnitKind;
use c6_rules::GameSpeed::{self, Epic, Standard};

fn combat_gold(kind: UnitKind, owner: PlayerId, victim_hp: i16, speed: GameSpeed) -> i64 {
    let (mut sim, (attacker, victim)) = scenario_at_speed(&[Major, Major], speed, |w| {
        rivals(w);
        w.player_mut(owner)
            .unwrap()
            .set_leader(Some(Leader::MansaMusa));
        let cavalry = spawn(w, owner, kind, if owner == A { 7 } else { 8 });
        let target = if victim_hp == 1 {
            UnitKind::Warrior
        } else {
            UnitKind::Musketman
        };
        let victim = if owner == A {
            spawn(w, B, target, 8)
        } else {
            spawn(w, A, target, 7)
        };
        w.edit_unit(victim, |u| u.hp = victim_hp);
        (if owner == A { cavalry } else { victim }, victim)
    });
    let before = sim.state().players().get(owner).unwrap().gold;
    attack(&mut sim, attacker, 8);
    assert_eq!(sim.state().units().get(victim).is_none(), victim_hp == 1);
    sim.state().players().get(owner).unwrap().gold - before
}

#[test]
fn unit_kills_pay_defeated_strength_on_either_side() {
    let r = stock_rules();
    let kind = r
        .leader(Some(Leader::MansaMusa))
        .unwrap()
        .unit(UnitKind::Knight);
    assert_eq!(combat_gold(kind, A, 1, Standard), 2_000);
    assert_eq!(combat_gold(kind, B, 1, Epic), 3_000);
    assert_eq!(combat_gold(kind, A, 100, Standard), 0);
    assert_eq!(combat_gold(UnitKind::Knight, A, 1, Standard), 0);
}

#[test]
#[ignore = "requires C6_GOTM_226 pointing to scripts/gotm/extract.py output for 782811 and 785829"]
fn gotm_226_mandekalu() {
    let pair: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_226").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_MANSA_MUSA");
    assert_eq!(pair["seat"]["speed"], "GAMESPEED_STANDARD");
    let r = stock_rules();
    let kind = r
        .leader(Some(Leader::MansaMusa))
        .unwrap()
        .unit(UnitKind::Knight);
    let key = format!("UNIT_{}", r.unit(kind).key.to_ascii_uppercase());
    assert_eq!(pair["totals"]["UnitsTrainedByType"][&key], 5);
    assert_eq!(pair["totals"]["UnitsKilledByType"][&key], 13);

    // The save does not identify individual victims. Test a controlled
    // Warrior kill, without inferring a treasury total from the count.
    let gold = combat_gold(kind, A, 1, Standard);
    eprintln!("{key} vs Warrior, gold in hundredths {gold}");
    assert_eq!(gold, 2_000);
}
