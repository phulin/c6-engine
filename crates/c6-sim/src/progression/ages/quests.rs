//! Dedication quests award score directly, independently of historic moments.
use crate::WorldMut;
use crate::modifiers::{EvalContext, has_flag};
use crate::state::{EraQuest, GameState, PlayerKind};
use c6_core::{PlayerId, UnitId};
use c6_rules::{
    BuildingDef, CompiledRules, Dedication, DistrictRole, Domain, Era, MilitaryFormation, RuleFlag,
    UnitClass,
};

pub(super) fn active(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    d: Dedication,
) -> bool {
    state.players().get(actor).is_some_and(|p| {
        p.ages.dedications.contains(d as usize)
            && p.alive
            && p.kind == PlayerKind::Major
            && (!p.ages.age.is_golden()
                || has_flag(
                    rules,
                    state,
                    RuleFlag::GoldenAgeQuests,
                    &EvalContext::for_player(actor),
                ))
    })
}

pub(crate) fn award(world: &mut WorldMut<'_>, actor: PlayerId, source: EraQuest) {
    let rules = world.rules();
    if active(rules, world.state(), actor, source.dedication()) {
        let score = match source {
            EraQuest::MapDiscovery => 3,
            EraQuest::Conversion | EraQuest::ArmyKilled => 2,
            _ => 1,
        };
        world.award_era_score(actor, score, Some(source));
    }
}

/// Apply only to an extraction, never to a transferred or stolen artifact.
pub fn artifact_extracted(world: &mut WorldMut<'_>, actor: PlayerId) {
    award(world, actor, EraQuest::Artifact);
}

pub(crate) fn building(world: &mut WorldMut<'_>, actor: PlayerId, def: &BuildingDef) {
    let rules = world.rules();
    if def.yields.science != 0 {
        award(world, actor, EraQuest::ScienceBuilding);
    }
    if def.work_slots != 0 {
        award(world, actor, EraQuest::CultureBuilding);
    }
    if rules.district(def.district).role == DistrictRole::Aerodrome {
        award(world, actor, EraQuest::AerodromeBuilding);
    }
    if def
        .prereq_tech
        .is_some_and(|k| rules.tech(k).era >= Era::Industrial)
        || def
            .prereq_civic
            .is_some_and(|k| rules.civic(k).era >= Era::Industrial)
    {
        award(world, actor, EraQuest::IndustrialBuilding);
    }
}

pub(crate) fn kill(
    world: &mut WorldMut<'_>,
    victor: PlayerId,
    attacker: Option<UnitId>,
    dead: UnitId,
) {
    let rules = world.rules();
    let s = world.state();
    let Some(victim) = s.units().get(dead) else {
        return;
    };
    if s.players()
        .get(victim.owner)
        .is_none_or(|p| p.kind == PlayerKind::Barbarian)
    {
        return;
    }
    let naval = rules.unit(victim.kind).domain == Domain::Sea;
    // XP2 tests the attacking unit on both the attacker and defender death paths.
    let robot = attacker
        .and_then(|id| s.units().get(id))
        .is_some_and(|u| rules.unit(u.kind).promotion_class == UnitClass::GiantDeathRobot);
    match victim.formation {
        MilitaryFormation::Single => (),
        MilitaryFormation::Corps => award(world, victor, EraQuest::CorpsKilled),
        MilitaryFormation::Army => award(world, victor, EraQuest::ArmyKilled),
    }
    if naval {
        award(world, victor, EraQuest::NavalKill);
    }
    if robot {
        award(world, victor, EraQuest::RobotKill);
    }
}
