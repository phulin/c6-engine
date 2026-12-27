use super::*;
use c6_rules::{BeliefKind, Era, great_people::individuals};
use c6_state::{climate::MapSize, great_people::Past};

fn cost(era: Era, world_era: Era, start: Era, speed: c6_rules::GameSpeed) -> i32 {
    let mut points = [30, 60, 120, 240, 420, 660, 960, 1320, 1320][era as usize];
    // The configured opening era is exempt. Each step uses the full gap.
    if world_era != start {
        let gap = (era as i32 - world_era as i32).max(0);
        for _ in 0..gap {
            points += points * gap * 30 / 100;
        }
    }
    speed.adjust(points) / 5 * 5
}

fn prophet_limit(rules: &CompiledRules, s: &GameState) -> usize {
    let cap = match s.climate().map_size {
        Some(MapSize::Duel) => 2,
        Some(MapSize::Tiny) => 3,
        Some(MapSize::Small) => 4,
        Some(MapSize::Standard) => 5,
        Some(MapSize::Large) => 6,
        Some(MapSize::Huge) => 7,
        None => usize::MAX,
    };
    let followers = rules
        .beliefs
        .iter()
        .filter(|b| b.kind == BeliefKind::Follower)
        .count();
    cap.min(followers).min(rules.beliefs.len() - followers)
}

fn past_prophets(s: &GameState) -> usize {
    s.great_people()
        .past
        .iter()
        .filter(|p| {
            p.person
                .definition()
                .is_some_and(|d| d.class == Class::Prophet)
        })
        .count()
}

fn draw(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    class: Class,
    min: Era,
    ignore_limit: bool,
) -> Option<Offer> {
    let state = w.state();
    if class == Class::Prophet
        && !ignore_limit
        && past_prophets(state) >= prophet_limit(rules, state)
    {
        return None;
    }
    let mut candidates = Vec::new();
    let mut era = Era::Future;
    for (id, d) in individuals() {
        if d.class != class
            || d.era < min
            || d.era > era
            || state.great_people().past.iter().any(|p| p.person == id)
        {
            continue;
        }
        if d.era < era {
            era = d.era;
            candidates.clear();
        }
        candidates.push(id);
    }
    if candidates.is_empty() {
        return None;
    }
    let index = w.gameplay_rng().below(candidates.len() as u32) as usize;
    Some(Offer {
        person: candidates[index],
        cost: cost(
            era,
            w.state().world_era(),
            w.state().start_era(),
            w.state().game_speed(),
        ),
        claimant: None,
        passed: Default::default(),
    })
}

/// Draw starting offers once, before any scenario-specific scripted RNG.
pub fn initialize(rules: &CompiledRules, w: &mut WorldMut<'_>) {
    if w.state().great_people().initialized {
        return;
    }
    let mut current = [None; Class::COUNT];
    let start = w.state().start_era();
    for class in Class::TIMELINE {
        current[class as usize] = draw(rules, w, class, start, false);
    }
    w.edit_great_people(|g| {
        g.current = current;
        g.initialized = true;
    });
}

pub(super) fn replace(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    person: IndividualId,
    recipient: Option<(PlayerId, UnitId)>,
) {
    let def = person.definition().unwrap();
    let entry = Past {
        person,
        turn: w.state().turn(),
        recipient,
    };
    w.edit_great_people(|g| {
        g.past.push(entry);
        g.current[def.class as usize] = None;
    });
    let min = w.state().world_era().max(def.era);
    let next = draw(rules, w, def.class, min, false);
    w.edit_great_people(|g| g.current[def.class as usize] = next);
}

// Arabia receives the last Prophet once the outstanding offer fills the cap.
// If no offer survives, the guarantee can draw outside the ordinary pool.
pub(super) fn check_guarantee(rules: &CompiledRules, w: &mut WorldMut<'_>) {
    let class = Class::Prophet;
    let s = w.state();
    let offered = s.great_people().offer(class);
    if offered.is_some() && past_prophets(s) + 1 != prophet_limit(rules, s) {
        return;
    }
    let Some(actor) = s.players().iter().find_map(|(id, p)| {
        (p.alive
            && p.kind == PlayerKind::Major
            && p.religion.is_none()
            && !s.great_people().received(id, class)
            && crate::modifiers::has_flag(
                rules,
                s,
                RuleFlag::LastProphet,
                &EvalContext::for_player(id),
            )
            && spawn_plot(rules, s, id, class).is_some())
        .then_some(id)
    }) else {
        return;
    };
    if let Some(offer) = offered {
        grant(rules, w, actor, offer.person, Recruitment::Points);
    } else if s.start_era() < Era::Industrial
        && let Some(offer) = draw(rules, w, class, Era::Ancient, true)
    {
        w.edit_great_people(|g| g.current[class as usize] = Some(offer));
        grant(rules, w, actor, offer.person, Recruitment::Points);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prices_compound_the_entire_gap_before_rounding_to_five() {
        let price = |era| {
            cost(
                Era::Renaissance,
                era,
                Era::Ancient,
                c6_rules::GameSpeed::Standard,
            )
        };
        assert_eq!(price(Era::Ancient), 240);
        assert_eq!(price(Era::Classical), 610);
        assert_eq!(price(Era::Medieval), 310);
        assert_eq!(price(Era::Modern), 240);
        assert_eq!(
            cost(
                Era::Renaissance,
                Era::Classical,
                Era::Ancient,
                c6_rules::GameSpeed::Quick
            ),
            410
        );
    }
}
