//! XP2 team declarations expand into directed pairs. Defensive pacts respond only to a primary
//! declaration. City-states follow their suzerain on either side of every war.
use crate::WorldMut;
use crate::state::{GameState, PlayerKind, diplomacy::WarCause};
use crate::{GameEvent, progression};
use c6_core::{EntityId, PlayerId};
use c6_rules::{CompiledRules, StockIds};

/// Team declarations run in ascending player order. An unteamed side
/// (notably a city-state) makes the declaration strictly bilateral.
fn pairs(
    s: &GameState,
    a: PlayerId,
    b: PlayerId,
) -> impl Iterator<Item = (PlayerId, PlayerId)> + use<> {
    let mut left = c6_core::BitMask64::EMPTY;
    let mut right = c6_core::BitMask64::EMPTY;
    if let (Some(x), Some(y)) = (s.team_of(a), s.team_of(b)) {
        for (id, p) in s.players().iter().filter(|(_, p)| p.alive) {
            if p.team == x {
                left.insert(id.index());
            }
            if p.team == y {
                right.insert(id.index());
            }
        }
    } else {
        left.insert(a.index());
        right.insert(b.index());
    }
    left.iter_ones().flat_map(move |i| {
        right
            .iter_ones()
            .map(move |j| (PlayerId::from_index(i), PlayerId::from_index(j)))
    })
}

pub(crate) fn teams_friendly(s: &GameState, actor: PlayerId, target: PlayerId) -> bool {
    s.same_team(actor, target)
        || pairs(s, actor, target).any(|(x, y)| {
            let relation = s.diplomacy().get(x, y);
            relation.friendship || relation.alliance || relation.permanent_alliance
        })
}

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
    // The issuer alone must meet the cause and cooldown requirements,
    // but a single friendly pair bars war between the entire teams.
    if teams_friendly(s, actor, target) {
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
    peace_eligible(s, actor, target)?;
    if s.diplomacy()
        .deals()
        .iter()
        .any(|d| !d.active && d.between(actor, target))
    {
        return Err("already negotiating");
    }
    Ok(())
}

/// Acceptance rechecks the war even though the proposal itself is outstanding.
pub(super) fn peace_eligible(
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
    if b.kind == PlayerKind::CityState && enemy_patron(s, actor, target) {
        return Err("still at war with suzerain");
    }
    if !matches!(
        s.diplomacy().war_cause(actor, target),
        Some(WarCause::Suzerain(_))
    ) && s.turn() < rel.war_declared_turn + s.game_speed().half(10) as u32
    {
        return Err("minimum war duration has not elapsed");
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

pub(crate) fn defer(w: &mut WorldMut<'_>, reports: Vec<GameEvent>) {
    for event in reports {
        match event {
            crate::GameEvent::WarDeclared { aggressor, target } => {
                w.report_patronage_war(aggressor, target, true)
            }
            crate::GameEvent::PeaceMade { a, b } => w.report_patronage_war(a, b, false),
            _ => unreachable!("minor alignment reports only war transitions"),
        }
    }
}

// Both participants' Influence listeners test the same minor and major.
// SetAtWar meets the parties before recording the outer declaration, so
// both nested signals finish first. The contact itself is already known.
pub(super) fn on_minor_contact(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    major: PlayerId,
    minor: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    for _ in [major, minor] {
        if let Some(patron) = w.state().suzerain(minor)
            && w.state().diplomacy().at_war(major, patron)
        {
            begin(rules, w, minor, major, WarCause::Suzerain(patron), events);
        }
    }
}

fn begin(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
    events: &mut Vec<GameEvent>,
) {
    // XP2 SetAtWar meets the players before recording the war. A minor
    // following its suzerain can be the opponent's first contact with it.
    // Survey its capital and draw the quest before begin_war cancels it.
    progression::boosts::met_with_events(rules, w, a, b, events);
    // IndividualDeclareWarOn removes visitors on both sides. Only a
    // directly attacked host also blocks and clears the real delegation.
    let influence = [(a, b), (b, a)].into_iter().find_map(|(sender, host)| {
        let s = w.state();
        (s.players().get(host)?.kind == PlayerKind::CityState
            && s.players().get(sender)?.kind == PlayerKind::Major)
            .then(|| (sender, super::influence::Influence::before(s, host, sender)))
    });
    w.begin_war(a, b, cause);
    use super::intelligence::gossip::{Gossip, notify};
    notify(w, Gossip::ReceivedWar, b, Some(a));
    notify(w, Gossip::DeclaredWar, a, Some(b));
    // XP2 installs the emergency listener before player diplomacy listeners.
    // This declaration's own grievances are still pending at the aid check.
    super::congress::emergency::war(w, a, b, cause);
    if let Some((sender, before)) = influence {
        before.resolve(rules, w, sender);
    }
    // Both direct and inherited declarations dispatch OnWarDeclared.
    // Defensive Tactics checks only the initiator's status. Suzerain wars
    // qualify for Nationalism even though they award no casus belli moment.
    if let Some(boost) = &rules.boosts {
        if w.state().players().get(a).unwrap().kind == PlayerKind::Major {
            progression::boost_civic(rules, w, b, boost.receive_war);
        }
        if !matches!(
            cause,
            WarCause::Surprise | WarCause::Formal | WarCause::DefensivePact | WarCause::Emergency
        ) {
            progression::boost_civic(rules, w, a, boost.casus_belli);
        }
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
    // Each OnWarDeclared listener runs to completion before the next
    // city-state responds. Only majors can be patrons, so a declaration
    // between two minors ends this chain. Existing wars are legal here.
    let kinds = [a, b].map(|id| w.state().players().get(id).unwrap().kind);
    if kinds.contains(&PlayerKind::Major) && !kinds.contains(&PlayerKind::FreeCities) {
        for index in 0..w.state().players().slot_count() {
            let minor = PlayerId::from_index(index);
            if minor == a || minor == b {
                continue;
            }
            let Some(patron) = w.state().suzerain(minor) else {
                continue;
            };
            let opponent = if patron == a {
                b
            } else if patron == b {
                a
            } else {
                continue;
            };
            if w.state().diplomacy().at_war(patron, opponent) {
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

fn finish(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    treaty: bool,
    events: &mut Vec<GameEvent>,
) {
    let links = [(b, a), (a, b)].map(|(donor, viewer)| {
        (
            donor,
            viewer,
            w.state().diplomacy().get(donor, viewer).sight_blockers,
        )
    });
    w.end_war(a, b, treaty);
    // Removing the last blocker on an existing grant also surveys
    // discoveries made while sight was suspended.
    for (donor, viewer, before) in links {
        let s = w.state();
        if before != 0
            && s.diplomacy().get(donor, viewer).sight_blockers == 0
            && (w.sight_patron(donor) == Some(viewer)
                || crate::visibility::allied_sight(rules, s, donor, viewer))
        {
            crate::visibility::grant_map(rules, w, donor, viewer);
        }
    }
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
    expand(rules, ids, w, a, b, cause, events);
    align_minors(rules, w, events);
}

/// Emergency declarations override normal eligibility.
pub(super) fn emergency(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    expand(rules, ids, w, a, b, WarCause::Emergency, events);
}

fn expand(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
    events: &mut Vec<GameEvent>,
) {
    for (actor, target) in pairs(w.state(), a, b) {
        if !w.state().is_at_war(actor, target) {
            individual(rules, ids, w, actor, target, cause, events);
        }
    }
}

fn individual(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    cause: WarCause,
    events: &mut Vec<GameEvent>,
) {
    let minor = w.state().players().get(b).unwrap().kind == PlayerKind::CityState;
    begin(rules, w, a, b, cause, events);
    if matches!(cause, WarCause::DefensivePact | WarCause::Emergency) {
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
    }
    let amount = warmonger_percent(rules, w.state(), a, cause);
    let patron = minor.then(|| w.state().suzerain(b)).flatten();
    // Each OnWarDeclared listener handles its own defensive pact before
    // checking contact and sampling the signed grievance balance.
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let s = w.state();
        if id == a {
            continue;
        }
        if !minor
            && s.diplomacy().get(b, id).alliance
            && !s.same_team(id, b)
            && eligible(s, id, a).is_ok()
        {
            expand(rules, ids, w, id, a, WarCause::DefensivePact, events);
        }
        grievances(w, a, b, id, minor, patron, amount);
    }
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

fn grievances(
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    id: PlayerId,
    minor: bool,
    patron: Option<PlayerId>,
    amount: i32,
) {
    use crate::state::diplomacy::GrievanceReason::*;
    let s = w.state();
    let d = s.diplomacy();
    if !d.has_met(id, a) {
        return;
    }
    let (points, reason) = if id == b {
        (
            amount,
            if minor {
                WarOnCityState(b)
            } else {
                WarDeclared
            },
        )
    } else if minor {
        let points = if patron == Some(id) {
            100
        } else if s.effective_envoys(id, b) > 0 {
            50
        } else {
            return;
        };
        (points, WarOnCityState(b))
    } else {
        // The victim's own charge may have reversed the balance by
        // the time a later friend or ally receives the declaration.
        let shared = if d.get(a, b).grievances > d.get(b, a).grievances {
            amount * 25 / 100
        } else {
            amount
        };
        let rel = d.get(id, b);
        if rel.alliance {
            (shared * 50 / 100, WarOnAlly(b))
        } else if rel.friendship {
            (shared * 25 / 100, WarOnFriend(b))
        } else {
            return;
        }
    };
    w.record_grievances(a, id, points, reason);
}

fn enemy_patron(s: &GameState, actor: PlayerId, minor: PlayerId) -> bool {
    s.suzerain(minor)
        .is_some_and(|patron| s.is_at_war(actor, patron))
}

/// Influence::OnCityLiberated requests peace after restoring envoys.
/// MakePeaceWith(false) checks time since the last war change even if
/// destruction already cleared the war. Only an accepted request signals.
pub(super) fn peace_on_liberation(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    minor: PlayerId,
    liberator: PlayerId,
) {
    let s = w.state();
    let rel = s.diplomacy().get(minor, liberator);
    let until = if rel.at_war {
        rel.war_declared_turn + s.game_speed().half(10) as u32
    } else {
        rel.peace_until
    };
    if s.turn() >= until
        || matches!(
            s.diplomacy().war_cause(minor, liberator),
            Some(WarCause::Suzerain(_))
        )
    {
        let mut events = Vec::new();
        individual_peace(rules, w, minor, liberator, &mut events);
        align_minors(rules, w, &mut events);
    }
}

/// GrantPlayerSuzerainship requests peace even with a neutral city-state.
/// IndividualMakePeaceWith waives the minimum turns but still checks the
/// existing suzerain before it resets the war clock and unblocks envoys.
pub(super) fn peace_for_suzerainty(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    minor: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    if !enemy_patron(w.state(), actor, minor) {
        individual_peace(rules, w, actor, minor, events);
        align_minors(rules, w, events);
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
    for (actor, target) in pairs(w.state(), a, b) {
        if w.state().diplomacy().at_war(actor, target) {
            individual_peace(rules, w, actor, target, events);
        }
    }
    align_minors(rules, w, events);
}

fn individual_peace(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    finish(rules, w, a, b, true, events);
    peace_listeners(rules, w, a, b, None, events);
}

fn peace_listeners(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    departing_patron: Option<PlayerId>,
    events: &mut Vec<GameEvent>,
) {
    // Influence::OnPeaceDeclared also fires on neutral pairs, even
    // before contact. Each listener issues its own MakePeaceWith.
    // Only majors can have followers, so recursion ends at two minors.
    if ![a, b].into_iter().any(|id| {
        w.state()
            .players()
            .get(id)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    }) {
        return;
    }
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
            // The acting city-state has a patron, waiving the minimum
            // duration. An opposing patron still blocks separate peace
            // until that side's own listener has settled with us.
            // UpdateSuzerain still exposes the old patron of the
            // requesting minor until its withdrawal has finished.
            let opposing = if other == a {
                departing_patron.or_else(|| w.state().suzerain(a))
            } else {
                w.state().suzerain(b)
            };
            if !opposing.is_some_and(|p| w.state().is_at_war(id, p)) {
                individual_peace(rules, w, id, other, events);
            }
        }
    }
}

fn living_minor(s: &GameState, id: PlayerId) -> bool {
    s.players()
        .get(id)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
}

/// Reconcile missing war and peace transitions after changes in patronage.
/// A stable relation here does not dispatch a fresh declaration.
pub(crate) fn align_minors(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    align_patronage(rules, w, events, None);
}

pub(super) fn align_patronage(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
    changed: Option<(PlayerId, Option<PlayerId>)>,
) {
    if let Some((minor, Some(old))) = changed {
        // UpdateSuzerain visits the departing city's wars in player order.
        // Only a major that started the war retains a direct claim. A
        // responding minor may have issued the last declaration, but the
        // withdrawing city still requests peace and clears its own clock.
        let wars = w.state().diplomacy().war_mask(minor);
        for raw in wars.iter_ones() {
            let other = PlayerId::from_index(raw);
            let s = w.state();
            if other == old || !s.diplomacy().at_war(minor, other) {
                continue;
            }
            let Some(player) = s.players().get(other).filter(|p| p.alive) else {
                continue;
            };
            match player.kind {
                PlayerKind::Major if s.diplomacy().get(other, minor).initiated_war.is_none() => {}
                PlayerKind::CityState if !enemy_patron(s, minor, other) => {}
                _ => continue,
            }
            finish(rules, w, minor, other, false, events);
            peace_listeners(rules, w, minor, other, Some(old), events);
        }
    }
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
        }
    }
    // UpdateSuzerain withdraws sight after inherited peace and before
    // border enforcement and the return of any levied units.
    if let Some((minor, Some(patron))) = changed {
        w.change_shared_sight(minor, patron, false);
    }
    // UpdateSuzerain closes the former patron's borders, then recalls
    // the cohort before the replacement declares any wars. A returned
    // unit in the old patron's territory must face that declaration as
    // a minor unit. Finish both peace passes before consulting war masks
    // for new sponsors, even when several patrons changed together.
    for i in 0..w.state().players().slot_count() {
        let minor = PlayerId::from_index(i);
        if living_minor(w.state(), minor) {
            // A change first withdraws the old patron's access. Keep
            // independent policy grants, but wait for the new patron's
            // declarations and map exchange before opening its borders.
            let patron = if changed.is_some_and(|(host, _)| host == minor) {
                None
            } else {
                w.state().suzerain(minor)
            };
            crate::movement::borders::minor(rules, w, minor, patron);
        }
    }
    if !w.state().diplomacy().levies().is_empty() {
        super::levy::settle_with_rules(rules, w);
    }
    // Notify the former patron after control returns, even on a tie.
    if let Some((minor, Some(old))) = changed {
        w.report_usurpation(old, minor);
    }
    // UpdateSuzerain walks all living enemies of the new patron, even
    // opponents that have already responded to an earlier declaration.
    if let Some((minor, _)) = changed
        && let Some(patron) = w.state().suzerain(minor)
    {
        for index in 0..w.state().players().slot_count() {
            let opponent = PlayerId::from_index(index);
            let s = w.state();
            if opponent != minor
                && s.diplomacy().at_war(patron, opponent)
                && s.players().get(opponent).is_some_and(|p| {
                    p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
                })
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
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        for i in 0..w.state().players().slot_count() {
            let minor = PlayerId::from_index(i);
            if !living_minor(w.state(), minor) {
                continue;
            }
            let Some(patron) = w.state().suzerain(minor) else {
                continue;
            };
            let inherited = w.state().diplomacy().war_mask(patron);
            for raw in inherited.iter_ones() {
                let opponent = PlayerId::from_index(raw);
                let s = w.state();
                // CanDeclareWarOn exempts a suzerain declaration from
                // the existing-war check. A previously attacked city-state
                // now becomes the initiator, without refunding the attacker's
                // envoys or lifting its separate influence block.
                let follows = !s.diplomacy().at_war(minor, opponent)
                    || (kind == PlayerKind::Major
                        && s.diplomacy().get(opponent, minor).initiated_war.is_some());
                if opponent != minor
                    && follows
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
