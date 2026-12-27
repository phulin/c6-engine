//! Primary declarations only. Defensive pacts and suzerainty have independent entry rules.
use crate::modifiers::{EvalContext, has_flag};
use c6_core::PlayerId;
use c6_rules::{CompiledRules, Dedication, RuleFlag, StockIds};
use c6_state::{GameState, PlayerKind, diplomacy::WarCause};

pub fn can_declare_war_with_cause(
    r: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
) -> bool {
    select(r, ids, s, a, b, Some(cause)).is_ok()
}

pub(crate) fn select(
    r: &CompiledRules,
    ids: StockIds,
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
    justified(r, ids, s, a, b, cause)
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
    ids: StockIds,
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
        Holy => civic(ids.c_diplomatic_service) && history.converted_on.is_some(),
        Liberation | Reconquest => {
            let reconquest = cause == Reconquest;
            let unlocked = if reconquest {
                civic(ids.c_defensive_tactics)
            } else {
                civic(ids.c_diplomatic_service)
                    || (civic(ids.c_defensive_tactics) && flag(a, RuleFlag::EarlyLiberationWar))
            };
            unlocked
                && s.cities().iter().any(|(_, city)| {
                    city.owner == b
                        && city.owner_before_occupation.is_some_and(|prior| {
                            if reconquest {
                                return prior == a;
                            }
                            let rel = s.diplomacy().get(a, prior);
                            (rel.friendship || rel.alliance)
                                && s.players()
                                    .get(prior)
                                    .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                        })
                })
        }
        Protectorate => {
            civic(ids.c_defensive_tactics)
                && s.players().iter().any(|(minor, p)| {
                    p.alive
                        && p.kind == PlayerKind::CityState
                        && s.is_at_war(b, minor)
                        && s.suzerain(minor) == Some(a)
                })
        }
        Colonial => civic(ids.c_nationalism) && actor.era as i32 - target.era as i32 >= 2,
        Territorial => {
            let unlocked = civic(ids.c_mobilization)
                || (civic(ids.c_military_training) && flag(a, RuleFlag::EarlyTerritorialWar));
            unlocked
                && s.cities()
                    .iter()
                    .filter(|(_, city)| {
                        city.owner == a
                            && s.cities().iter().any(|(_, other)| {
                                other.owner == b
                                    && s.board().geometry().distance(city.plot, other.plot) <= 10
                            })
                    })
                    .nth(1)
                    .is_some()
        }
        GoldenAge => {
            actor.ages.age.is_golden()
                && actor.ages.dedications.contains(Dedication::ToArms as usize)
        }
        Ideological => {
            civic(ids.c_ideology)
                && actor.government.is_some()
                && target.government.is_some()
                && actor.government != target.government
                && r.government(actor.government).tier == 3
                && r.government(target.government).tier == 3
        }
        Retribution => {
            civic(ids.c_early_empire)
                && history.broken_promise_on.is_some_and(|turn| {
                    s.turn().saturating_sub(turn) < s.game_speed().half(30) as u32
                })
        }
        Emergency | Surprise | DefensivePact | Suzerain(_) => false,
    }
}
