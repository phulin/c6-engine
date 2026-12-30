//! Isolate the XP2 upgrade command on a friendly Chinese plot. The native
//! exporter uses one-based levels and whole or fractional remaining moves.
use super::*;
use crate::{Command, UnitOrder, economy::actions::prepare_upgrade};
use c6_core::MovementPoints;
use c6_rules::{Domain, GameSpeed, MilitaryFormation, Terrain};
use serde::Deserialize;

#[derive(Deserialize)]
struct Veteran {
    kind: String,
    xp: u16,
    level: u8,
    hp: i16,
    promotions: Vec<String>,
    embarked: bool,
    formation: i8,
    moves: f64,
    attacks_remaining: u8,
}

#[derive(Deserialize)]
struct Source {
    #[serde(flatten)]
    unit: Veteran,
    upgrade_cost: i64,
    upgrade_resource: Option<String>,
    upgrade_resource_cost: i32,
}

#[derive(Deserialize)]
struct Case {
    key: String,
    src: Source,
    dst: Veteran,
    techs: Vec<String>,
    civics: Vec<String>,
    policies: Vec<String>,
}

fn name(key: &str) -> String {
    match key {
        "TECH_THE_WHEEL" => "wheel".into(),
        "CIVIC_DRAMA_POETRY" => "drama_and_poetry".into(),
        "CIVIC_GAMES_RECREATION" => "games_and_recreation".into(),
        _ => key.split_once('_').unwrap().1.to_ascii_lowercase(),
    }
}

fn formation(n: i8) -> MilitaryFormation {
    match n {
        -1 | 0 => MilitaryFormation::Single,
        1 => MilitaryFormation::Corps,
        _ => panic!("unexpected formation {n}"),
    }
}

fn duel_at_speed(speed: c6_rules::GameSpeed) -> GameState {
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            speed,
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = CHINA;
    let p = w.state().players().get(owner).unwrap();
    let settler = *p
        .units
        .iter()
        .find(|&&id| w.state().units().get(id).unwrap().kind == c6_core::UnitKind::Settler)
        .unwrap();
    let site = lifecycle::can_found_city(r, w.state(), owner, settler).unwrap();
    lifecycle::apply_found_city(&mut w, owner, settler, site, String::new());
    s
}

fn replay(mut s: GameState, case: Case) {
    let r = stock_rules();
    let Case {
        key,
        src,
        dst,
        techs,
        civics,
        policies,
    } = case;
    let old = &src.unit;
    let def = r.units.iter().find(|d| d.key == name(&old.kind)).unwrap();
    let city = capital(&s, CHINA);
    let center = s.cities().get(city).unwrap().plot;
    let plot = if def.domain == Domain::Air {
        center
    } else {
        s.board()
            .geometry()
            .neighborhood(center, 1)
            .skip(1)
            .find(|&p| {
                s.board().owner(p) == Some(CHINA)
                    && s.board().is_passable_land(p)
                    && !s.units().iter().any(|(_, u)| u.plot == p)
            })
            .unwrap()
    };
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(CHINA);
    if old.embarked || def.domain == Domain::Sea {
        w.set_terrain(plot, Terrain::Coast, false);
    }
    let resource = w.edit_player(CHINA, |p| {
        for k in techs {
            p.setup_facts().techs.insert(
                r.techs
                    .iter()
                    .find(|d| d.key == name(&k))
                    .unwrap()
                    .kind
                    .index(),
            );
        }
        for k in civics {
            p.setup_facts().civics.insert(
                r.civics
                    .iter()
                    .find(|d| d.key == name(&k))
                    .unwrap()
                    .kind
                    .index(),
            );
        }
        for k in policies {
            p.active_policies_mut()
                .push(r.policies.iter().find(|d| d.key == name(&k)).unwrap().kind);
        }
        // Fund exactly the quote, independent of other transactions in the poll.
        p.set_gold(src.upgrade_cost * 100);
        let resource = src
            .upgrade_resource
            .map(|k| r.resources.iter().find(|d| d.key == name(&k)).unwrap().kind);
        if let Some(rk) = resource {
            p.strategic_stock[rk.index()] = src.upgrade_resource_cost;
        }
        resource
    });
    let unit = spawn_unit(&mut w, CHINA, def.kind, plot, None);
    if def.domain == Domain::Air {
        w.base_aircraft(unit, crate::state::air::Base::Center(city));
    }
    {
        w.set_unit_hp(unit, old.hp);
        w.set_unit_level(unit, old.level - 1);
        w.set_unit_xp(unit, old.xp);
        w.set_unit_formation(unit, formation(old.formation));
        w.set_unit_embarked(unit, old.embarked);
        w.set_unit_movement(unit, MovementPoints::from_q8((old.moves * 256.) as u32));
    };
    for k in &old.promotions {
        let promo = r.promotions.iter().find(|d| d.key == name(k)).unwrap().kind;
        crate::progression::choices::set(&mut w, unit, promo);
    }
    let plan = prepare_upgrade(r, &s, CHINA, unit)
        .unwrap_or_else(|e| panic!("{key} {} -> {}: {e}", old.kind, dst.kind));
    assert_eq!(r.unit(plan.next_kind).key, name(&dst.kind), "{key}");
    assert_eq!(plan.gold_cost_hundredths, src.upgrade_cost * 100, "{key}");
    assert_eq!(r.unit(plan.next_kind).prereq_resource, resource, "{key}");
    assert_eq!(
        plan.resource,
        resource
            .filter(|_| src.upgrade_resource_cost > 0)
            .map(|rk| (rk, src.upgrade_resource_cost)),
        "{key}"
    );
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(CHINA, Command::Unit(UnitOrder::UpgradeUnit { unit }))
        .unwrap();
    let s = sim.state();
    let p = s.players().get(CHINA).unwrap();
    assert_eq!(p.gold, 0, "{key}");
    assert!(p.strategic_stock.iter().all(|&n| n == 0), "{key}");
    assert!(s.units().get(unit).is_none());
    let u = s
        .units()
        .iter()
        .find(|(_, u)| u.plot == plot && u.kind == plan.next_kind && u.owner == CHINA)
        .unwrap()
        .1;
    assert_eq!(
        (u.hp, u.xp, u.level + 1),
        (dst.hp, dst.xp, dst.level),
        "{key}"
    );
    assert_eq!(
        (u.formation, u.embarked),
        (formation(dst.formation), dst.embarked),
        "{key}"
    );
    assert_eq!(u.attacks_remaining, dst.attacks_remaining, "{key}");
    assert_eq!(f64::from(u.movement.q8()) / 256., dst.moves, "{key}");
    let mut actual: Vec<_> = u
        .promotions
        .iter_ones()
        .map(|i| r.promotions[i].key.clone())
        .collect();
    let mut expected: Vec<_> = dst.promotions.iter().map(|k| name(k)).collect();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected, "{key}");
}

#[test]
#[ignore = "python3 scripts/native/civvis_upgrade.py supplies the CIVVIS observations"]
fn recorded() {
    let cases: Vec<Case> =
        serde_json::from_slice(&std::fs::read(std::env::var("CIVVIS_UPGRADE").unwrap()).unwrap())
            .unwrap();
    assert_eq!(cases.len(), 255);
    let s = duel_at_speed(GameSpeed::Online);
    for c in cases {
        replay(s.clone(), c);
    }
}

#[test]
fn standard_wounded_veteran_skips_two_tiers_with_both_discounts() {
    // 10 + 2*(240-40) at half price, and half of 20 niter.
    let veteran = |kind: &str, moves| Veteran {
        kind: kind.into(),
        xp: 23,
        level: 2,
        hp: 43,
        promotions: vec!["PROMOTION_TORTOISE".into()],
        embarked: false,
        formation: 0,
        moves,
        attacks_remaining: 1,
    };
    replay(
        duel_at_speed(GameSpeed::Standard),
        Case {
            key: "Standard".into(),
            src: Source {
                unit: veteran("UNIT_WARRIOR", 1.),
                upgrade_cost: 205,
                upgrade_resource: Some("RESOURCE_NITER".into()),
                upgrade_resource_cost: 10,
            },
            dst: veteran("UNIT_MUSKETMAN", 0.),
            techs: ["TECH_IRON_WORKING", "TECH_APPRENTICESHIP", "TECH_GUNPOWDER"]
                .map(String::from)
                .into(),
            civics: vec!["CIVIC_MERCENARIES".into()],
            policies: ["POLICY_PROFESSIONAL_ARMY", "POLICY_RETINUES"]
                .map(String::from)
                .into(),
        },
    );
}
