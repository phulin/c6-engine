//! Dedication quests award score directly, independently of historic moments.
use crate::modifiers::{EvalContext, has_flag};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{
    BuildingDef, CompiledRules, Dedication, DistrictRole, Domain, Era, MilitaryFormation, RuleFlag,
    UnitClass,
};
use c6_state::{Board, GameState, Player, PlayerKind, WorldMut};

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

pub(crate) fn award(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    d: Dedication,
    score: u32,
) {
    if score != 0 && active(rules, world.state(), actor, d) {
        world.edit_age(actor, |p| p.era_score = p.era_score.saturating_add(score));
    }
}

/// Apply only to an extraction, never to a transferred or stolen artifact.
pub fn artifact_extracted(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    award(rules, world, actor, Dedication::WishYouWereHere, 1);
}

pub(crate) fn building(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    def: &BuildingDef,
) {
    if def.yields.science != 0 {
        award(rules, world, actor, Dedication::FreeInquiry, 1);
    }
    if def.work_slots != 0 {
        award(rules, world, actor, Dedication::PenBrushAndVoice, 1);
    }
    if rules.district(def.district).role == DistrictRole::Aerodrome {
        award(rules, world, actor, Dedication::SkyAndStars, 1);
    }
    if def
        .prereq_tech
        .is_some_and(|k| rules.tech(k).era >= Era::Industrial)
        || def
            .prereq_civic
            .is_some_and(|k| rules.civic(k).era >= Era::Industrial)
    {
        award(rules, world, actor, Dedication::HeartbeatOfSteam, 1);
    }
}

pub(crate) fn kill(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    victor: PlayerId,
    attacker: Option<UnitId>,
    dead: UnitId,
) {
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
    let score = match victim.formation {
        MilitaryFormation::Single => 0,
        MilitaryFormation::Corps => 1,
        MilitaryFormation::Army => 2,
    };
    award(rules, world, victor, Dedication::ToArms, score);
    if naval {
        award(rules, world, victor, Dedication::HicSuntDracones, 1);
    }
    if robot {
        award(rules, world, victor, Dedication::AutomatonWarfare, 1);
    }
}

/// Track distinct discoveries within a batch before sight is published.
/// The persistent discovery mask also covers exploration before the quest.
#[derive(Default)]
pub(crate) struct Discoveries {
    quest: bool,
    found_wonder: bool,
    found_continent: bool,
    continents: [u64; 4],
    wonders: u64,
    count: u32,
    initialized: bool,
}
impl Discoveries {
    pub(crate) fn start(rules: &CompiledRules, s: &GameState, actor: PlayerId) -> Option<Self> {
        let quest = active(rules, s, actor, Dedication::HicSuntDracones);
        let p = s.players().get(actor)?;
        let boost = rules.boosts.as_ref().is_some_and(|b| {
            p.kind == PlayerKind::Major
                && ((!p.has_tech(b.natural_wonder)
                    && !p.tech_boosts.contains(b.natural_wonder.index()))
                    || (!p.has_civic(b.continent) && !p.civic_boosts.contains(b.continent.index())))
        });
        (quest || boost).then_some(Self {
            quest,
            ..Self::default()
        })
    }

    fn mark(&mut self, b: &Board, plot: PlotId) {
        let c = b.continent(plot) as usize;
        if c != 0 {
            let word = &mut self.continents[c / 64];
            let bit = 1 << (c % 64);
            let new = *word & bit == 0;
            self.found_continent |= new;
            self.count += u32::from(new);
            *word |= bit;
        }
        if let Some(wonder) = b.natural_wonder(plot) {
            let bit = 1 << wonder.index();
            let new = self.wonders & bit == 0;
            self.found_wonder |= new;
            self.count += u32::from(new);
            self.wonders |= bit;
        }
    }

    pub(crate) fn visit(&mut self, p: &Player, b: &Board, i: usize) {
        if p.discovered.contains(i) {
            return;
        }
        if !self.initialized {
            for j in p.discovered.iter_ones() {
                self.mark(b, PlotId::from_index(j));
            }
            self.count = 0;
            self.found_wonder = false;
            self.found_continent = false;
            self.initialized = true;
        }
        self.mark(b, PlotId::from_index(i));
    }

    pub(crate) fn finish(self, rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
        if let Some(b) = &rules.boosts {
            if self.found_wonder {
                crate::progression::boost_tech(rules, world, actor, b.natural_wonder);
            }
            if self.found_continent
                && self.continents.iter().map(|v| v.count_ones()).sum::<u32>() > 1
            {
                crate::progression::boost_civic(rules, world, actor, b.continent);
            }
        }
        if self.quest && self.count != 0 {
            world.edit_age(actor, |p| {
                p.era_score = p.era_score.saturating_add(3 * self.count)
            });
        }
    }
}
