//! The ledger identifies the unit and owner but omits coordinates and acquisition method.
use super::*;
use crate::WorldMut;
use crate::state::MomentKey;
use crate::{progression, world::spawn_unit};
use c6_core::{TechKind, UnitKind};

fn archer(w: &mut WorldMut<'_>, owner: PlayerId, leader: Leader) -> c6_core::UnitKind {
    let r = stock_rules();
    let kind = r.leader(Some(leader)).unwrap().unit(UnitKind::Archer);
    let p = w.player_mut(owner).unwrap();
    p.leader = Some(leader);
    p.unique_units.insert(kind.index());
    kind
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_unique_archer_moments() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Use land in each seat's ending territory solely as placement controls.
    for (turn, seat, leader, index, sites) in [
        (22, 7, Leader::Amanitore, 100, [2514, 2512, 2597]),
        (29, 6, Leader::LadySixSky, 133, [1681, 1682, 1765]),
    ] {
        let owner = PlayerId::new(seat);

        let kind = archer(&mut w, owner, leader);
        assert_eq!(r.unit(kind).collection_index, index);
        assert!(!economy::trainable_unit_type(
            r,
            w.state().players().get(PlayerId::new(0)).unwrap(),
            kind
        ));
        w.set_turn(turn);
        let before = w.state().players().get(owner).unwrap().ages.era_score;
        // Two extra creations probe duplicate suppression and Machinery only.
        for (copy, plot) in sites.into_iter().enumerate() {
            assert_eq!(pair["end"]["plots"][plot]["saved_owner"], seat);
            let unit = spawn_unit(&mut w, owner, kind, PlotId::new(plot as u32), None);
            progression::unit_created(&mut w, unit);
            let p = w.state().players().get(owner).unwrap();
            assert_eq!(p.ages.era_score, before + 4);
            assert!(
                w.state()
                    .history()
                    .contains(&(owner, MomentKey::UniqueUnit(kind)))
            );
            assert_eq!(
                p.tech_boosts.contains(TechKind::Machinery.index()),
                copy == 2
            );
        }
    }
}

#[test]
fn gotm_226_archer_training_and_upgrades() {
    let r = stock_rules();
    let owner = PlayerId::new(0);
    for (leader, cost, moves, melee, ranged, turns, price, xp) in [
        (Leader::Amanitore, 70, 3, 17, 30, 11, 8000, 384),
        (Leader::LadySixSky, 60, 2, 15, 28, 12, 6000, 256),
    ] {
        let (mut s, city) = synthetic_capital();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let kind = archer(&mut w, owner, leader);
        let def = r.unit(kind);
        assert_eq!(
            (
                def.cost,
                def.melee,
                def.ranged,
                def.sight,
                def.range,
                def.maintenance
            ),
            (cost, melee, ranged, 2, 2, 1)
        );
        assert!(def.flags.can_attack_after_moving && !def.flags.exerts_zoc);
        assert_eq!(def.obsolete_tech, r.unit(UnitKind::Archer).obsolete_tech);
        let item = ProductionItem::Unit(kind);
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        w.player_mut(owner)
            .unwrap()
            .techs
            .insert(TechKind::Archery.index());
        economy::can_produce(r, w.state(), city, item).unwrap();
        assert!(
            economy::can_produce(r, w.state(), city, ProductionItem::Unit(UnitKind::Archer))
                .is_err()
        );
        let capital = w.state().cities().get(city).unwrap();
        assert_eq!(
            economy::production_turns(r, w.state(), capital, item, 500),
            Some(turns)
        );
        let center = capital.plot;
        economy::complete_item(&mut w, city, item);
        let p = w.state().players().get(owner).unwrap();
        let trained = w.state().units().get(p.units[0]).unwrap();
        assert_eq!(trained.kind, kind);
        assert_eq!(trained.movement, MovementPoints::from_whole(moves));
        assert_eq!(
            progression::experience::multiplier_q8(r, w.state(), trained, true),
            xp
        );
        w.player_mut(owner).unwrap().set_gold(100000);
        let old = spawn_unit(
            &mut w,
            owner,
            UnitKind::Slinger,
            PlotId::new(center.index() as u32 + 1),
            None,
        );
        let plan = economy::actions::prepare_upgrade(r, w.state(), owner, old).unwrap();
        assert_eq!((plan.next_kind, plan.gold_cost_hundredths), (kind, price));
        let new = economy::actions::apply_upgrade(&mut w, owner, plan);
        assert_eq!(w.state().units().get(new).unwrap().kind, kind);
        w.player_mut(owner)
            .unwrap()
            .techs
            .insert(TechKind::Machinery.index());
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        assert_eq!(
            economy::available_upgrade(r, w.state().players().get(owner).unwrap(), kind),
            Some(UnitKind::Crossbowman)
        );
    }
}

#[test]
fn gotm_226_hulche_attack_and_capital_range() {
    let r = stock_rules();
    for (site, distance, bonus) in [(2, 6, 5), (1, 7, 0)] {
        let (mut s, _) = synthetic_capital();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let owner = PlayerId::new(0);
        let enemy = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        let kind = archer(&mut w, owner, Leader::LadySixSky);
        let from = PlotId::new(site);
        let to = PlotId::new(0);
        assert_eq!(
            w.state().board().geometry().distance(PlotId::new(55), from),
            distance
        );
        let shooter = spawn_unit(&mut w, owner, kind, from, None);
        let target = spawn_unit(&mut w, enemy, UnitKind::Warrior, to, None);
        for hp in [100, 99] {
            w.edit_unit(target, |u| u.hp = hp);
            let rt = SimRuntime::rebuild(w.state());
            let opponent = Some(combat::CombatTarget::Unit(target));
            let attack = combat::evaluate_unit_strength(
                crate::World::from_parts(r, w.state(), &rt),
                shooter,
                true,
                AttackMode::Ranged,
                opponent,
                from,
                to,
            );
            assert_eq!(attack, 28 + bonus + if hp < 100 { 5 } else { 0 });
            let defense = combat::evaluate_unit_strength(
                crate::World::from_parts(r, w.state(), &rt),
                shooter,
                false,
                AttackMode::Melee,
                opponent,
                to,
                from,
            );
            assert_eq!(defense, 15 + bonus);
        }
    }
}
