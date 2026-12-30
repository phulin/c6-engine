//! Primary declarations only. Defensive pacts and suzerainty have independent entry rules.
use crate::modifiers::{EvalContext, has_flag};
use crate::state::{GameState, PlayerKind, diplomacy::WarCause};
use c6_core::CivicKind;
use c6_core::PlayerId;
use c6_rules::{CompiledRules, Dedication, RuleFlag};

pub fn can_declare_war_with_cause(
    r: &CompiledRules,
    s: &GameState,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
) -> bool {
    select(r, s, a, b, Some(cause)).is_ok()
}

pub(crate) fn select(
    r: &CompiledRules,
    s: &GameState,
    a: PlayerId,
    b: PlayerId,
    requested: Option<WarCause>,
) -> Result<WarCause, &'static str> {
    super::war::eligible(s, a, b)?;
    if !s.diplomacy().has_met(a, b) {
        return Err("have not met target");
    }
    let cause = requested.unwrap_or_else(|| default_cause(s, a, b));
    justified(r, s, a, b, cause)
        .then_some(cause)
        .ok_or("declaration unavailable")
}

pub(super) fn default_cause(s: &GameState, a: PlayerId, b: PlayerId) -> WarCause {
    if s.players()
        .get(b)
        .is_some_and(|p| p.kind == PlayerKind::Major)
        && denounced(s, a, b, s.game_speed().half(5) as u32)
    {
        WarCause::Formal
    } else {
        WarCause::Surprise
    }
}

fn denounced(s: &GameState, a: PlayerId, b: PlayerId, delay: u32) -> bool {
    let d = s.diplomacy();
    d.get(b, a).history.denounced_on.is_some()
        || d.get(a, b)
            .history
            .denounced_on
            .is_some_and(|turn| s.turn().saturating_sub(turn) >= delay)
}

pub(super) fn justified(
    r: &CompiledRules,
    s: &GameState,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
) -> bool {
    use WarCause::*;
    let actor = s.players().get(a).unwrap();
    let target = s.players().get(b).unwrap();
    let flag = |p, f| has_flag(r, s, f, &EvalContext::for_player(p));
    if cause == Surprise {
        return matches!(target.kind, PlayerKind::Major | PlayerKind::CityState)
            && !flag(a, RuleFlag::NoSurpriseWar)
            && !flag(b, RuleFlag::NoSurpriseWar);
    }
    let delay = if matches!(cause, Protectorate | GoldenAge) {
        0
    } else {
        s.game_speed().half(5) as u32
    };
    if target.kind != PlayerKind::Major || !denounced(s, a, b, delay) {
        return false;
    }
    let civic = |c: c6_core::CivicKind| actor.has_civic(c);
    let history = s.diplomacy().get(a, b).history;
    match cause {
        Formal => true,
        Holy => civic(CivicKind::DiplomaticService) && history.converted_on.is_some(),
        Liberation | Reconquest => {
            let reconquest = cause == Reconquest;
            let unlocked = if reconquest {
                civic(CivicKind::DefensiveTactics)
            } else {
                civic(CivicKind::DiplomaticService)
                    || (civic(CivicKind::DefensiveTactics) && flag(a, RuleFlag::EarlyLiberationWar))
            };
            unlocked
                && if reconquest {
                    s.diplomacy().get(b, a).occupies_original_city
                } else {
                    s.players().iter().any(|(prior, p)| {
                        let rel = s.diplomacy().get(a, prior);
                        p.alive
                            && p.kind == PlayerKind::Major
                            && (rel.friendship || rel.alliance)
                            && s.diplomacy().get(b, prior).occupies_original_city
                    })
                }
        }
        Protectorate => {
            civic(CivicKind::DefensiveTactics)
                && s.players().iter().any(|(minor, p)| {
                    p.alive
                        && p.kind == PlayerKind::CityState
                        && s.is_at_war(b, minor)
                        && s.suzerain(minor) == Some(a)
                })
        }
        Colonial => civic(CivicKind::Nationalism) && actor.era as i32 - target.era as i32 >= 2,
        Territorial => {
            let unlocked = civic(CivicKind::Mobilization)
                || (civic(CivicKind::MilitaryTraining) && flag(a, RuleFlag::EarlyTerritorialWar));
            unlocked && super::neighbors::adjacent(s, a, b)
        }
        GoldenAge => {
            actor.ages.age.is_golden()
                && actor.ages.dedications.contains(Dedication::ToArms as usize)
        }
        Ideological => {
            civic(CivicKind::Ideology)
                && actor.government.is_some()
                && target.government.is_some()
                && actor.government != target.government
                && r.government(actor.government).tier == 3
                && r.government(target.government).tier == 3
        }
        Retribution => {
            civic(CivicKind::EarlyEmpire)
                && history.broken_promise_on.is_some_and(|turn| {
                    s.turn().saturating_sub(turn) < s.game_speed().half(30) as u32
                })
        }
        Emergency | Surprise | DefensivePact | Suzerain(_) => false,
    }
}
