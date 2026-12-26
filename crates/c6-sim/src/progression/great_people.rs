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
        for &did in &c.districts {
            if let Some(d) = world.state().districts().get(did)
                && d.completed
                && !d.pillaged
                && let Some(class) = rules.district(d.kind).gp_class
            {
                let mut ctx = crate::modifiers::EvalContext::for_city(actor, cid);
                ctx.great_person = Some(class);
                let pct = crate::modifiers::sum_i32(rules, world.state(), c6_rules::TargetKind::Player,
                    c6_rules::Channel::GreatPersonPointsPercent, &ctx);
                gains[class as usize] += (100 + pct).max(0);
            }
        }
    }
    if gains.iter().all(|&g| g == 0) {
        return;
    }

    let thresholds = world.state().gp_thresholds();
    let mut recruited = Vec::new();
    let has_religion = world.state().players().get(actor).is_some_and(|p| p.religion.is_some());

    if let Some(pm) = world.player_mut(actor) {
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

    let capital_plot = world
        .state()
        .players()
        .get(actor)
        .and_then(|p| world.state().cities().get(p.capital))
        .map(|c| c.plot);

    for class_idx in recruited {
        let class = match class_idx {
            0 => GreatPersonClass::General,
            1 => GreatPersonClass::Scientist,
            2 => GreatPersonClass::Merchant,
            3 => GreatPersonClass::Prophet,
            _ => GreatPersonClass::Writer,
        };
        super::ages::record(world, actor, super::ages::Moment::GreatPerson);
        world.bump_gp_threshold(class, 4000);
        match class {
            GreatPersonClass::Prophet => {
                if let Some(plot) = capital_plot {
                    let def = rules.unit(ids.great_prophet);
                    let mp = MovementPoints::from_whole(def.base_movement as u32);
                    world.spawn_unit(Unit {
                        id: UnitId::NONE,
                        owner: actor,
                        kind: ids.great_prophet,
                        plot,
                        hp: Unit::MAX_HP,
                        movement: mp,
                        movement_start: mp,
                        has_moved: false,
                        attacks_remaining: 0,
                        charges: 1,
                        xp: 0,
                        level: 0,
                        promotions: Default::default(),
                        formation: Default::default(),
                        exit_cost: Default::default(),
                        escort: None,
                        fortified_turns: 0,
                        embarked: false,
                        standing_order: StandingOrder::None,
                        acted_this_turn: false,
                        religion: None,
                    });
                }
            }
            GreatPersonClass::General => {
                if let Some(plot) = capital_plot {
                    let def = rules.unit(ids.great_general);
                    let mp = MovementPoints::from_whole(def.base_movement as u32);
                    world.spawn_unit(Unit {
                        id: UnitId::NONE,
                        owner: actor,
                        kind: ids.great_general,
                        plot,
                        hp: Unit::MAX_HP,
                        movement: mp,
                        movement_start: mp,
                        has_moved: false,
                        attacks_remaining: 0,
                        charges: 1,
                        xp: 0,
                        level: 0,
                        promotions: Default::default(),
                        formation: Default::default(),
                        exit_cost: Default::default(),
                        escort: None,
                        fortified_turns: 0,
                        embarked: false,
                        standing_order: StandingOrder::None,
                        acted_this_turn: false,
                        religion: None,
                    });
                }
            }
            GreatPersonClass::Scientist => {
                if let Some(p) = world.player_mut(actor) {
                    p.science_overflow += 15_000;
                }
            }
            GreatPersonClass::Merchant => {
                if let Some(p) = world.player_mut(actor) {
                    p.gold += 20_000;
                    p.trade_capacity = p.trade_capacity.saturating_add(1);
                }
            }
            GreatPersonClass::Writer => {
                if let Some(p) = world.player_mut(actor) {
                    p.culture_overflow += 15_000;
                    p.lifetime_culture += 15_000;
                }
            }
        }
    }
}
