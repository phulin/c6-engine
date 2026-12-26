//! Era score is cumulative. Only points earned since the last world-era transition
//! count toward the next age.
use c6_core::{BitMask64, PlayerId};
use c6_rules::{Age, Dedication, Era};
use c6_state::{Player, PlayerKind, WorldMut};

#[derive(Clone, Copy, Debug)]
pub enum Moment {
    Camp,
    Wonder,
    Religion,
    GreatPerson,
    Park,
    NewEra,
    Eureka,
    Inspiration,
    SpecialtyDistrict,
    Conversion,
    SpaceMilestone { world_first: bool },
}

pub fn record(world: &mut WorldMut<'_>, actor: PlayerId, moment: Moment) {
    record_with_rules(c6_rules::stock_rules().0, world, actor, moment);
}

pub(crate) fn record_with_rules(
    rules: &c6_rules::CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    moment: Moment,
) {
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    if p.kind != PlayerKind::Major {
        return;
    }
    let dedicated =
        |d: Dedication| !p.ages.age.is_golden() && p.ages.dedications.contains(d as usize);
    let points = match moment {
        Moment::SpaceMilestone { world_first: true } => 5,
        Moment::SpaceMilestone { world_first: false } => 3,
        Moment::Camp | Moment::Park => 2,
        Moment::Wonder | Moment::Religion => 4,
        Moment::GreatPerson | Moment::NewEra => 1,
        Moment::Eureka if dedicated(Dedication::FreeInquiry) => 1,
        Moment::Inspiration if dedicated(Dedication::PenBrushAndVoice) => 1,
        Moment::SpecialtyDistrict if dedicated(Dedication::Monumentality) => 1,
        Moment::Conversion if dedicated(Dedication::ExodusOfTheEvangelists) => 2,
        _ => return,
    };
    let bonus = if points >= 2 {
        crate::modifiers::sum_i32(
            rules,
            world.state(),
            c6_rules::TargetKind::Player,
            c6_rules::Channel::MomentScore,
            &crate::modifiers::EvalContext::for_player(actor),
        )
        .max(0) as u32
    } else {
        0
    };
    let points = points + bonus;
    world.edit_age(actor, |p| p.era_score = p.era_score.saturating_add(points));
}

pub fn available(p: &Player) -> impl Iterator<Item = Dedication> + '_ {
    Dedication::ALL
        .into_iter()
        .filter(move |&d| p.ages.dedication_choices > 0 && !p.ages.dedications.contains(d as usize))
}

pub fn thresholds(p: &Player) -> (u32, u32) {
    let normal =
        (12 + p.cities.len() as i32 + p.ages.age_threshold_adjustment as i32).max(1) as u32;
    let normal = p.ages.era_start_score.saturating_add(normal);
    (normal, normal.saturating_add(12))
}

pub fn advance(world: &mut WorldMut<'_>, era: Era) -> Vec<(PlayerId, Age)> {
    if era <= world.state().world_era() {
        return Vec::new();
    }
    world.set_world_era(era);
    let ages: Vec<_> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, p)| {
            let (normal, golden) = thresholds(p);
            let age = if p.ages.era_score < normal {
                Age::Dark
            } else if p.ages.era_score < golden {
                Age::Normal
            } else if p.ages.age == Age::Dark {
                Age::Heroic
            } else {
                Age::Golden
            };
            (id, age)
        })
        .collect();
    for &(id, age) in &ages {
        world.edit_age(id, |p| {
            p.age = age;
            p.era_start_score = p.era_score;
            p.age_threshold_adjustment += match age {
                Age::Dark => -5,
                Age::Golden | Age::Heroic => 5,
                Age::Normal => 0,
            };
            p.dedications = BitMask64::EMPTY;
            p.dedication_choices = if age == Age::Heroic { 3 } else { 1 };
        });
    }
    ages
}
