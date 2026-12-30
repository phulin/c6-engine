//! BuildQueue v16. Infer multiplicities only, never the order of policy edits.
use super::*;
use crate::progression::{ages, government};
use crate::state::{Board, Player, PlayerKind, ProductionItem::*};
use c6_core::BuildingKind;
use c6_core::{PlayerId, UnitId};
use c6_rules::{Age, Dedication, Era, stock_rules};

fn withdraw(w: &mut WorldMut<'_>, actor: PlayerId, key: &str) {
    let card = w
        .rules()
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    let mut p = w.player_mut(actor).unwrap();
    let slots = p.active_policies_mut();
    let index = slots.len();
    slots.push(card);
    government::retract_policy_modifiers(w, actor, card);
    // Only the synthetic cases use unpositioned cards.
    w.player_mut(actor)
        .unwrap()
        .active_policies_mut()
        .remove(index);
}

fn factor(r: &CompiledRules, s: &GameState, id: CityId, item: ProductionItem) -> i64 {
    let city = s.cities().get(id).unwrap();
    let calc = |mode| production_scale(r, s, city, item, mode);
    let value = calc(Calculation::Invest);
    assert_eq!(
        value,
        calc(Calculation::TurnsLeft {
            rate: 256,
            extra: 0
        }),
        "{item:?}"
    );
    value
}

pub(crate) fn compare_construction_tables(
    r: &CompiledRules,
    s: &GameState,
    id: CityId,
    tables: &serde_json::Value,
) {
    let owner = s.cities().get(id).unwrap().owner;
    let sky = r
        .policies
        .iter()
        .find(|p| p.key == "skyscrapers")
        .unwrap()
        .kind;
    let plot = s.cities().get(id).unwrap().plot;
    for (group, (early, military)) in
        tables
            .as_array()
            .unwrap()
            .iter()
            .zip([(6, 3), (3, 2), (1, 2), (0, 2), (0, 0)])
    {
        let mut state = s.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        // Isolate the submitted multipliers from the earlier control.
        w.edit_city(id, |c| c.construction_rounding = Default::default());
        w.player_mut(owner).unwrap().set_policy_slots(&[]);
        for _ in 0..early {
            withdraw(&mut w, owner, "corvee");
        }
        for _ in 0..military {
            withdraw(&mut w, owner, "veterancy");
        }
        w.player_mut(owner).unwrap().active_policies_mut().push(sky);
        let ticks = |item| factor(r, w.state(), id, item);
        for d in r.available_buildings() {
            assert_eq!(
                group[1][d.collection_index as usize],
                ticks(Building(d.kind)),
                "{} {:?}",
                d.key,
                group[0]
            );
        }
        for d in &r.wonders {
            assert_eq!(
                group[1][d.collection_index as usize],
                ticks(Wonder { kind: d.kind, plot }),
                "{} {:?}",
                d.key,
                group[0]
            );
        }
        for d in r.available_districts() {
            assert_eq!(
                group[2][d.collection_index as usize],
                ticks(District { kind: d.kind, plot }),
                "{} {:?}",
                d.key,
                group[0]
            );
        }
    }
}

#[test]
fn construction_withdrawal_keeps_other_eras_and_live_dedication_separate() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(12, 8, true, c6_rules::Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        96,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    let found = |w: &mut WorldMut<'_>, p| {
        crate::lifecycle::apply_found_city(w, a, UnitId::NONE, PlotId::new(p), String::new())
    };
    let old = found(&mut w, 38);
    let output = crate::economy::city_yields(r, w.state(), old);
    let plot = PlotId::new(39);
    let harbor = District {
        kind: c6_core::DistrictKind::Harbor,
        plot,
    };
    let lighthouse = Building(BuildingKind::Lighthouse);
    let city = w.state().cities().get(old).unwrap();
    let price = crate::economy::city_production_cost_hundredths(r, w.state(), city, lighthouse);
    assert_eq!(
        production_turns(r, w.state(), city, lighthouse, price),
        Some(1)
    );
    withdraw(&mut w, a, "veterancy");
    withdraw(&mut w, a, "corvee");
    let city = w.state().cities().get(old).unwrap();
    assert_eq!(
        crate::economy::city_production_cost_hundredths(r, w.state(), city, lighthouse),
        price
    );
    assert_eq!(
        production_turns(r, w.state(), city, lighthouse, price),
        Some(2)
    );
    assert_eq!(crate::economy::city_yields(r, w.state(), old), output);
    let new = found(&mut w, 44);
    for item in [harbor, lighthouse, RepairBuilding(BuildingKind::Lighthouse)] {
        assert_eq!(factor(r, w.state(), old, item), 255);
        assert_eq!(factor(r, w.state(), new, item), 256);
    }
    let sky = r
        .policies
        .iter()
        .find(|p| p.key == "skyscrapers")
        .unwrap()
        .kind;
    w.player_mut(a).unwrap().active_policies_mut().push(sky);
    withdraw(&mut w, a, "gothic_architecture");
    let wonder = |era| Wonder {
        kind: r.wonders.iter().find(|d| d.era == era).unwrap().kind,
        plot,
    };
    for (era, expected) in [
        (Era::Classical, 292),
        (Era::Medieval, 293),
        (Era::Industrial, 294),
    ] {
        assert_eq!(factor(r, w.state(), old, wonder(era)), expected);
    }
    w.set_world_era(Era::Industrial);
    w.edit_age(a, |p| {
        p.age = Age::Golden;
        p.dedications.insert(Dedication::HeartbeatOfSteam as usize);
    });
    ages::advance(&mut w, Era::Modern);
    assert_eq!(factor(r, w.state(), old, wonder(Era::Industrial)), 293);
    assert_eq!(factor(r, w.state(), old, wonder(Era::Classical)), 292);
    ages::advance(&mut w, Era::Atomic);
    assert_eq!(factor(r, w.state(), old, wonder(Era::Industrial)), 293);
}
