//! Great People point accrual (from districts & buildings) and recruitment.

use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_rules::{CompiledRules, GreatPersonClass, StockIds};
use c6_state::{PlayerKind, StandingOrder, Unit, WorldMut};

/// Accrue Great Person points for `actor` from completed specialty districts,
/// and recruit any Great Person whose threshold is met.
pub fn settle_great_people(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    if p.kind != PlayerKind::Major || p.cities.is_empty() {
        return;
    }
    let mut gains = [0i32; GreatPersonClass::COUNT];
    for &cid in &p.cities {
        let Some(c) = world.state().cities().get(cid) else {
            continue;
        };
        let mut local = [0; GreatPersonClass::COUNT];
        let mut ctx = crate::modifiers::EvalContext::for_city(actor, cid);
        for m in crate::modifiers::matching_modifiers(
            rules,
            world.state(),
            c6_rules::TargetKind::City,
            c6_rules::Channel::GreatPersonFlat,
            &ctx,
        ) {
            if let c6_rules::ModifierOp::GreatPersonPoints(class, n) = m.def.op {
                local[class as usize] += n;
            }
        }
        for bi in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            for &(class, amount) in &rules.buildings[bi].person_points {
                local[class as usize] += i32::from(amount);
            }
        }
        for &did in &c.districts {
            if let Some(d) = world.state().districts().get(did)
                && d.completed
                && !d.pillaged
                && let Some(class) = rules.district(d.kind).gp_class
            {
                ctx.great_person = Some(class);
                let bonus = crate::modifiers::sum_i32(
                    rules,
                    world.state(),
                    c6_rules::TargetKind::Player,
                    c6_rules::Channel::GreatPersonPointsFlat,
                    &ctx,
                );
                local[class as usize] += 1 + bonus;
            }
        }
        for class in GreatPersonClass::ALL {
            let base = local[class as usize];
            if base > 0 {
                ctx.great_person = Some(class);
                let pct = crate::modifiers::sum_i32(
                    rules,
                    world.state(),
                    c6_rules::TargetKind::Player,
                    c6_rules::Channel::GreatPersonPointsPercent,
                    &ctx,
                );
                gains[class as usize] += base * (100 + pct).max(0);
            }
        }
    }
    for class in GreatPersonClass::ALL {
        let mut ctx = crate::modifiers::EvalContext::for_player(actor);
        ctx.great_person = Some(class);
        gains[class as usize] += 100
            * crate::modifiers::sum_i32(
                rules,
                world.state(),
                c6_rules::TargetKind::Player,
                c6_rules::Channel::GreatPersonFlat,
                &ctx,
            );
    }
    if gains.iter().all(|&g| g == 0) {
        return;
    }

    let thresholds = world.state().gp_thresholds();
    let mut recruited = Vec::new();
    let has_religion = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.religion.is_some());

    if let Some(mut pm) = world.player_mut(actor) {
        for class_idx in 0..GreatPersonClass::COUNT {
            if gains[class_idx] == 0 {
                continue;
            }
            if class_idx == GreatPersonClass::Prophet as usize && has_religion {
                continue;
            }
            pm.gp_points[class_idx] = pm.gp_points[class_idx].saturating_add(gains[class_idx]);
            if pm.gp_points[class_idx] >= thresholds[class_idx] {
                pm.gp_points[class_idx] -= thresholds[class_idx];
                recruited.push(class_idx);
            }
        }
    }

    let capital = world.state().players().get(actor).unwrap().capital;
    for class_idx in recruited {
        use GreatPersonClass::*;
        let class = GreatPersonClass::ALL[class_idx];
        super::ages::record_with_rules(
            rules,
            world,
            actor,
            super::ages::Moment::GreatPerson(super::ages::Recruitment::Points),
        );
        world.bump_gp_threshold(class, 4000);
        let bonus = crate::modifiers::sum_i32(
            rules,
            world.state(),
            c6_rules::TargetKind::Player,
            c6_rules::Channel::GpFavor,
            &crate::modifiers::EvalContext::for_player(actor),
        );
        if bonus != 0 {
            let mut p = world.player_mut(actor).unwrap();
            p.diplomatic_favor = p.diplomatic_favor.saturating_add(bonus);
        }
        let kind = match class {
            General => ids.great_general,
            Prophet => ids.great_prophet,
            Writer => ids.great_writer,
            Artist => ids.great_artist,
            Musician => ids.great_musician,
            Engineer => ids.great_engineer,
            Admiral => ids.great_admiral,
            Scientist => {
                world.player_mut(actor).unwrap().science_overflow += 15_000;
                continue;
            }
            Merchant => {
                let mut p = world.player_mut(actor).unwrap();
                p.gold += 20_000;
                p.trade_capacity = p.trade_capacity.saturating_add(1);
                continue;
            }
        };
        if let Some(plot) = world.state().cities().get(capital).map(|c| c.plot) {
            let def = rules.unit(kind);
            let mp = MovementPoints::from_whole(def.base_movement as u32);
            world.spawn_unit(Unit {
                id: UnitId::NONE,
                tribe: None,
                owner: actor,
                kind,
                plot,
                hp: Unit::MAX_HP,
                movement: mp,
                movement_start: mp,
                has_moved: false,
                attacks_remaining: 0,
                charges: def.charges,
                xp: 0,
                level: 0,
                promotions: Default::default(),
                promotion_choices: None,
                formation: Default::default(),
                exit_cost: Default::default(),
                escort: None,
                fortified_turns: 0,
                embarked: false,
                fuel_penalty: 0,
                standing_order: StandingOrder::None,
                acted_this_turn: false,
                religion: None,
            });
        }
    }
}
