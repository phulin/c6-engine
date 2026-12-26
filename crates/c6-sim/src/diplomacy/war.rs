//! XP2 declarations are bilateral. Defensive pacts respond only to a primary
//! declaration. City-states follow their suzerain on either side of every war.
use crate::{GameEvent, progression};
use c6_core::{EntityId, PlayerId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{GameState, PlayerKind, WorldMut, diplomacy::WarCause};

pub(super) fn eligible(
    s: &GameState,
    actor: PlayerId,
    target: PlayerId,
) -> Result<(), &'static str> {
    if actor == target {
        return Err("cannot declare war on self");
    }
    let a = s.players().get(actor).ok_or("unknown actor")?;
    let b = s.players().get(target).ok_or("unknown target")?;
    if !a.alive || !b.alive {
        return Err("player eliminated");
    }
    if a.kind != PlayerKind::Major {
        return Err("only major players can initiate war");
    }
    if s.is_at_war(actor, target) {
        return Err("already at war");
    }
    let rel = s.diplomacy().get(actor, target);
    if rel.friendship || rel.alliance {
        return Err("active friendship or alliance");
    }
    if s.turn() < rel.peace_until {
        return Err("peace treaty still active");
    }
    Ok(())
}

pub fn can_declare_war(
    s: &GameState,
    actor: PlayerId,
    target: PlayerId,
) -> Result<(), &'static str> {
    let (rules, ids) = c6_rules::stock_rules();
    super::casus::select(rules, ids, s, actor, target, None).map(|_| ())
}

pub fn can_make_peace(
    s: &GameState,
    actor: PlayerId,
    target: PlayerId,
) -> Result<(), &'static str> {
    if actor == target {
        return Err("cannot make peace with self");
    }
    let a = s.players().get(actor).ok_or("unknown actor")?;
    let b = s.players().get(target).ok_or("unknown target")?;
    if !a.alive || !b.alive {
        return Err("player eliminated");
    }
    if a.kind != PlayerKind::Major || !matches!(b.kind, PlayerKind::Major | PlayerKind::CityState) {
        return Err("invalid peace participants");
    }
    let rel = s.diplomacy().get(actor, target);
    if !rel.at_war {
        return Err("not at war");
    }
    if b.kind == PlayerKind::CityState
        && s.suzerain(target)
            .is_some_and(|patron| s.is_at_war(actor, patron))
    {
        return Err("still at war with suzerain");
    }
    if !matches!(
        s.diplomacy().war_cause(actor, target),
        Some(WarCause::Suzerain(_))
    ) && s.turn() < rel.war_declared_turn + 10
    {
        return Err("war must last at least 10 turns before peace");
    }
    Ok(())
}

pub fn apply_declare_war(w: &mut WorldMut<'_>, actor: PlayerId, target: PlayerId) {
    let (rules, ids) = c6_rules::stock_rules();
    let cause = super::casus::default_cause(w.state(), actor, target);
    declare_with_cause(rules, ids, w, actor, target, cause, &mut Vec::new());
}

pub fn apply_make_peace(w: &mut WorldMut<'_>, actor: PlayerId, target: PlayerId) {
    peace(c6_rules::stock_rules().0, w, actor, target, &mut Vec::new());
}

pub(super) fn begin(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
    events: &mut Vec<GameEvent>,
) {
    let contact = !w.state().diplomacy().has_met(a, b);
    let influence = w
        .state()
        .players()
        .get(b)
        .filter(|p| p.kind == PlayerKind::CityState)
        .map(|_| super::influence::Influence::before(w.state(), b));
    super::congress::emergency::renege(w, a, b);
    w.begin_war(a, b, cause);
    // XP2 installs the emergency listener before player diplomacy listeners.
    // This declaration's own grievances are still pending at the aid check.
    super::congress::emergency::war(w, a, b, cause);
    if let Some(before) = influence {
        before.resolve(rules, w, a);
    }
    if contact {
        progression::ages::exploration::contact(rules, w, a, b);
    }
    if !matches!(
        cause,
        WarCause::Emergency
            | WarCause::Formal
            | WarCause::Surprise
            | WarCause::DefensivePact
            | WarCause::Suzerain(_)
    ) && w
        .state()
        .players()
        .get(b)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        progression::ages::record_with_rules(rules, w, a, progression::ages::Moment::CasusBelli);
    }
    crate::movement::borders::war_change(rules, w, a, b);
    crate::economy::trade::cancel_routes_between(w, a, b);
    events.push(GameEvent::WarDeclared {
        aggressor: a,
        target: b,
    });
}

fn finish(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    treaty: bool,
    events: &mut Vec<GameEvent>,
) {
    w.end_war(a, b, treaty);
    crate::movement::borders::war_change(rules, w, a, b);
    for (owner, other) in [(a, b), (b, a)] {
        w.change_weariness(owner, other, -2000);
        crate::lifecycle::ownership::reset_occupation(w, owner, Some(other));
    }
    events.push(GameEvent::PeaceMade { a, b });
}

pub(crate) fn declare_with_cause(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
    events: &mut Vec<GameEvent>,
) {
    if eligible(w.state(), a, b).is_err()
        || !super::casus::justified(rules, ids, w.state(), a, b, cause)
    {
        return;
    }
    declare_agreed(rules, ids, w, a, b, cause, events);
}

/// Both joint and third-party war share declarations already justified
/// by the terms. Recheck basic eligibility after automatic pact responses.
pub(super) fn declare_agreed(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
    events: &mut Vec<GameEvent>,
) {
    if eligible(w.state(), a, b).is_err() {
        return;
    }
    let minor = w.state().players().get(b).unwrap().kind == PlayerKind::CityState;
    begin(rules, w, a, b, cause, events);
    if cause == WarCause::DefensivePact {
        progression::boost_civic(rules, w, b, ids.c_defensive_tactics);
        align_minors(rules, w, events);
        super::levy::settle_with_rules(rules, w);
        return;
    }
    if !matches!(cause, WarCause::Surprise | WarCause::Formal) {
        let turn = w.state().turn();
        match cause {
            WarCause::Liberation => w.player_mut(a).unwrap().set_liberation_war_turn(Some(turn)),
            WarCause::Territorial => w
                .player_mut(a)
                .unwrap()
                .set_territorial_war_turn(Some(turn)),
            _ => {}
        }
        progression::boost_civic(rules, w, a, ids.c_nationalism);
    }
    if !minor {
        progression::boost_civic(rules, w, b, ids.c_defensive_tactics);
        // A pact does not invoke a second pact. Forced contact is allowed
        // here, but friendship and the ten-turn peace treaty still apply.
        for i in 0..w.state().players().slot_count() {
            let id = PlayerId::from_index(i);
            let s = w.state();
            if !s.diplomacy().get(b, id).alliance || eligible(s, id, a).is_err() {
                continue;
            }
            let met = s.diplomacy().has_met(id, a);
            begin(rules, w, id, a, WarCause::DefensivePact, events);
            if !met {
                for player in [id, a] {
                    progression::boosts::on_major_met(rules, ids, w, player);
                }
            }
            progression::boost_civic(rules, w, a, ids.c_defensive_tactics);
        }
    }
    grievances(
        w,
        a,
        b,
        minor,
        warmonger_percent(rules, w.state(), a, cause),
    );
    align_minors(rules, w, events);
    super::levy::settle_with_rules(rules, w);
}

/// The player's maximum affects declarations and combat weariness.
/// City capture uses a separate table of grievance percentages.
pub(super) fn warmonger_percent(
    r: &CompiledRules,
    s: &GameState,
    player: PlayerId,
    cause: WarCause,
) -> i32 {
    let base = cause.warmonger_percent();
    let limit = crate::modifiers::sum_i32(
        r,
        s,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::MaxWarmongerPercent,
        &crate::modifiers::EvalContext::for_player(player),
    );
    if limit > 0 { base.min(limit) } else { base }
}

fn grievances(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId, minor: bool, amount: i32) {
    let d = w.state().diplomacy();
    let defensive = d.get(a, b).grievances > d.get(b, a).grievances;
    let shared = if defensive { amount * 25 / 100 } else { amount };
    let patron = minor.then(|| w.state().suzerain(b)).flatten();
    w.add_grievances(a, b, amount);
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let s = w.state();
        if id == a
            || id == b
            || !s.diplomacy().has_met(id, a)
            || !s
                .players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            continue;
        }
        let rel = s.diplomacy().get(id, b);
        let points = if minor {
            if patron == Some(id) {
                100
            } else if s.effective_envoys(id, b) > 0 {
                50
            } else {
                0
            }
        } else if rel.alliance {
            shared * 50 / 100
        } else if rel.friendship {
            shared * 25 / 100
        } else {
            0
        };
        if points > 0 {
            w.add_grievances(a, id, points);
        }
    }
}

pub(crate) fn peace(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    if !w.state().diplomacy().at_war(a, b) {
        return;
    }
    finish(rules, w, a, b, true, events);
    // A peace declaration also reaches a directly attacked city-state
    // whose suzerain just made peace with the aggressor.
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        if id == a || id == b || !living_minor(w.state(), id) {
            continue;
        }
        if let Some(patron) = w.state().suzerain(id) {
            let other = if patron == a {
                b
            } else if patron == b {
                a
            } else {
                continue;
            };
            if w.state().diplomacy().at_war(id, other) {
                finish(rules, w, id, other, true, events);
            }
        }
    }
    align_minors(rules, w, events);
}

fn living_minor(s: &GameState, id: PlayerId) -> bool {
    s.players()
        .get(id)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
}

/// Resolve major opponents before minor opponents. Only majors can be
/// suzerains, so a second pass covers opposing city-states without recursion.
pub(crate) fn align_minors(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        for i in 0..w.state().players().slot_count() {
            let minor = PlayerId::from_index(i);
            if !living_minor(w.state(), minor) {
                continue;
            }
            let patron = w.state().suzerain(minor);
            let wars = w.state().diplomacy().war_mask(minor);
            for raw in wars.iter_ones() {
                let opponent = PlayerId::from_index(raw);
                let s = w.state();
                if !s.players().get(opponent).is_some_and(|p| p.kind == kind) {
                    continue;
                }
                // A direct attack survives changes in suzerainty.
                if let Some(WarCause::Suzerain(old)) =
                    s.diplomacy().get(minor, opponent).initiated_war
                    && (patron != Some(old) || !s.diplomacy().at_war(old, opponent))
                {
                    finish(rules, w, minor, opponent, patron == Some(old), events);
                }
            }
            if kind == PlayerKind::Major {
                crate::movement::borders::minor(rules, w, minor, patron);
            }
            let Some(patron) = patron else { continue };
            let inherited = w.state().diplomacy().war_mask(patron);
            for raw in inherited.iter_ones() {
                let opponent = PlayerId::from_index(raw);
                let s = w.state();
                if opponent != minor
                    && !s.diplomacy().at_war(minor, opponent)
                    && s.players()
                        .get(opponent)
                        .is_some_and(|p| p.alive && p.kind == kind)
                {
                    begin(
                        rules,
                        w,
                        minor,
                        opponent,
                        WarCause::Suzerain(patron),
                        events,
                    );
                }
            }
        }
    }
}
