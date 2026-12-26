//! Era score is cumulative. Only points earned since the last world-era transition
//! count toward the next age.
use c6_core::{BitMask64, PlayerId};
use c6_rules::{Age, Dedication, Era};
use c6_state::{Player, PlayerKind, WorldMut};

#[derive(Clone, Copy, Debug)]
pub enum Moment {
    Camp { plot: c6_core::PlotId },
    WeaponsProgram,
    Wonder,
    Pantheon,
    Religion,
    CompleteBeliefs { world_first: bool },
    WartimeConversion,
    HolyCityConversion,
    GreatPerson,
    Park { world_first: bool },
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
        // ProjectCompletedMomentDispatcher awards exactly one moment per
        // launch. Only the four space missions have a world-first variant.
        Moment::SpaceMilestone { world_first: true } => 4,
        Moment::SpaceMilestone { world_first: false } | Moment::WeaponsProgram => 2,
        Moment::Camp { plot } => {
            let state = world.state();
            if state.world_era() > Era::Medieval {
                return;
            }
            let geometry = state.board().geometry();
            let nearby = p.cities.iter().any(|&id| {
                state
                    .cities()
                    .get(id)
                    .is_some_and(|city| geometry.distance(plot, city.plot) <= 6)
            });
            if nearby { 3 } else { 2 }
        }
        Moment::Park { world_first: true } => 4,
        Moment::Park { world_first: false } => 3,
        // Pantheon obsolescence depends on the configured start era.
        // All matches currently start in the Ancient era.
        Moment::Pantheon
            if world
                .state()
                .players()
                .iter()
                .any(|(id, other)| id != actor && other.alive && other.pantheon.is_some()) =>
        {
            1
        }
        Moment::Pantheon => 2,
        Moment::WartimeConversion | Moment::CompleteBeliefs { world_first: false } => 3,
        Moment::HolyCityConversion | Moment::CompleteBeliefs { world_first: true } => 4,
        Moment::Religion if world.state().religions().is_empty() => 3,
        Moment::Religion => 2,
        Moment::Wonder => 4,
        Moment::GreatPerson | Moment::NewEra => 1,
        Moment::Eureka if dedicated(Dedication::FreeInquiry) => 1,
        Moment::Inspiration if dedicated(Dedication::PenBrushAndVoice) => 1,
        Moment::SpecialtyDistrict if dedicated(Dedication::Monumentality) => 1,
        Moment::Conversion if dedicated(Dedication::ExodusOfTheEvangelists) => 2,
        _ => return,
    };
    // Exodus grants era score directly, outside the historical moment bonus.
    let bonus = if points >= 2 && !matches!(moment, Moment::Conversion) {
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
    world.edit_age(actor, |p| {
        p.era_score = p.era_score.saturating_add(points);
        if matches!(moment, Moment::Park { .. }) {
            p.has_created_park = true;
        }
    });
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
