//! Scout sightings, delivery and recruitment for barbarian outposts.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{Expedition, ExpeditionProgress, GameState, PlayerKind, ScoutReport};
use c6_core::{PlayerId, PlotId, TribeId, UnitId};

/// An earlier sighting in the same step can already have claimed the report
/// or started the target owner's cooldown.
pub(crate) fn sighting(
    w: &mut WorldMut<'_>,
    id: TribeId,
    unit: UnitId,
    plot: PlotId,
    owner: PlayerId,
) {
    let s = w.state();
    let Some(player) = s.players().get(owner) else {
        return;
    };
    if s.turn() < s.raid_allowed_turn(owner) {
        return;
    }
    let allowed = s.turn().saturating_add(c6_rules::barbarians::raid_delay(
        player.difficulty().unwrap_or_default(),
    ));
    if player.kind == PlayerKind::Major
        && s.tribes()[id.index()].can_report()
        && let Some(city) = s
            .board()
            .city_owner(plot)
            .and_then(|cid| s.cities().get(cid))
        && city.owner == owner
    {
        w.start_scout_report(
            id,
            unit,
            Some(ScoutReport {
                city: city.id,
                plot: city.plot,
                owner,
                // Initial scouting uses Prince for a computer opponent.
                difficulty: player.human_difficulty.unwrap_or_default(),
            }),
        );
    }
    // Even a minor or an existing mission triggers the delay.
    w.set_raid_cooldown(owner, allowed);
}

pub(crate) fn delivery(s: &GameState, actor: PlayerId, scout: UnitId) -> Option<TribeId> {
    let u = s.units().get(scout)?;
    let id = u.tribe?;
    let t = s.tribes().get(id.index())?;
    if u.owner != actor
        || s.players().get(actor)?.kind != PlayerKind::Barbarian
        || t.scout != scout
        || t.report.is_none()
        || t.last_delivery == Some(s.turn())
    {
        return None;
    }
    // MoveUnitNode checks the plan before executing the swap and move.
    // A returning scout can notify even if its planned stop is blocked
    // during execution (Windows 55, request 39084).
    let mut q = crate::movement::SpatialQueries::new(s, actor);
    let distance = s.board().geometry().distance(u.plot, t.camp);
    let ready = distance <= 1
        || if t.returning {
            q.planner_can_reach(scout, t.camp, 1, 1, false)
        } else {
            q.planner_can_reach(scout, t.camp, 1, 0, true)
        };
    (ready
        && q.blocked_scout_report(scout).is_none()
        && (!crate::state::Tribe::protect_reporter(u, distance)
            || q.observed_influence()[u.plot.index()] == 0))
        .then_some(id)
}

// OnBehaviorTreeNotice refreshes the handicap for the next phase,
// including computer-controlled targets that initially reported Prince.
fn refresh_target(s: &GameState, mut report: ScoutReport) -> ScoutReport {
    if let Some(d) = s.players().get(report.owner).and_then(|p| p.difficulty()) {
        report.difficulty = d;
    }
    report
}

/// Commit the trigger before any controller can change boldness, earn
/// pillage points, or deliver a second target. Recruitment runs later.
fn launch(w: &mut WorldMut<'_>, id: TribeId, target: ScoutReport, assault: bool) {
    let started = w.state().turn();
    w.begin_tribe_muster(id, target, started, assault);
    let kind = if assault {
        Gossip::Invasion(target.city)
    } else {
        Gossip::Raid(target.city)
    };
    gossip::notify(w, kind, target.owner, None);
}

pub(super) fn activate_queue(w: &mut WorldMut<'_>, id: TribeId) {
    let turn = w.state().turn();
    let t = &w.state().tribes()[id.index()];
    if !t.alive || t.queue_checked == Some(turn) {
        return;
    }
    // A razed objective completes Attack City, but its concurrent Move
    // (Barbarian City Attack node 24) still needs the exact target. A
    // different army may have taken the city (Windows 58, turn 206).
    let s = w.state();
    let finished = t.expedition.as_ref().is_some_and(|e| {
        if !e.assault
            || !matches!(e.progress, ExpeditionProgress::AtTarget { .. })
            || s.city_at_plot(e.target.plot).is_some()
        {
            return false;
        }
        let Some(lead) = e.members.first().and_then(|&u| s.units().get(u)) else {
            return true;
        };
        let mut queries = crate::movement::SpatialQueries::new(s, lead.owner);
        reaches_target(s, lead.owner, id, e, 0, Some(&mut queries))
    });
    let start = w.take_queued_tribe_assault(id, turn);
    if finished {
        w.cancel_tribe_expedition(id);
        w.set_tribe_last_recruit(id, Some(turn));
    }
    if let Some((target, assault)) = start {
        launch(w, id, refresh_target(w.state(), target), assault);
    }
}

pub(crate) fn deliver(w: &mut WorldMut<'_>, id: TribeId) {
    activate_queue(w, id);
    let s = w.state();
    let turn = s.turn();
    let t = &s.tribes()[id.index()];
    let report = t
        .report
        .filter(|r| s.cities().get(r.city).is_some_and(|c| c.owner == r.owner))
        .map(|r| refresh_target(s, r));
    let ready = t.can_launch(turn) && t.boldness >= t.name.raid_boldness();
    w.deliver_tribe_report(id, turn);
    if let Some(report) = report {
        if ready && w.state().tribes()[id.index()].protection(report.owner) == 0 {
            launch(w, id, report, false);
        } else {
            w.add_tribe_delivered_report(id, report);
        }
    }
}

pub fn raid_bids(s: &GameState, actor: PlayerId, id: TribeId) -> Vec<UnitId> {
    let Some(player) = s
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Barbarian)
    else {
        return vec![];
    };
    let Some(t) = s.tribes().get(id.index()) else {
        return vec![];
    };
    let Some(target) = t.raid_target(s.turn()) else {
        return vec![];
    };
    let force = t
        .name
        .kind
        .force(target.difficulty, !t.assembling_assault(s.turn()))
        .available(s.rules(), player.techs, player.civics);
    let mut slots: [Vec<(UnitId, i16)>; 4] = Default::default();
    // A report reserves its scout when its tree runs. An earlier raid
    // can recruit the scout before ReturnScout takes control.
    let messenger =
        (t.report.is_some() && t.returning || t.last_delivery == Some(s.turn())).then_some(t.scout);
    for uid in player.units_in_slot_order() {
        let Some(u) = s.units().get(uid) else {
            continue;
        };
        if Some(uid) == messenger
            || u.tribe != Some(id)
            || u.hp <= 0
            || u.acted_this_turn
            || s.barbarian_captures()
                .iter()
                .any(|event| event.civilian == uid || event.captor == uid)
        {
            continue;
        }
        let Some(i) = force.slot(s.rules().unit(u.kind)) else {
            continue;
        };
        // XP2 replaces the first weaker member, not necessarily the
        // most damaged one. Equal health preserves roster order.
        let row = &mut slots[i];
        if row.len() < usize::from(force.slots[i].1) {
            row.push((uid, u.hp));
        } else if let Some(old) = row.iter_mut().find(|(_, hp)| *hp < u.hp) {
            *old = (uid, u.hp);
        }
    }
    slots.into_iter().flatten().map(|(uid, _)| uid).collect()
}

pub(crate) fn muster(
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
    recruits: &[UnitId],
) -> Option<([u8; 4], Vec<UnitId>)> {
    let r = s.rules();
    let player = s.players().get(actor)?;
    if player.kind != PlayerKind::Barbarian {
        return None;
    }
    let t = s.tribes().get(id.index())?;
    let target = t.raid_target(s.turn())?;
    let assault = t.assembling_assault(s.turn());
    let force =
        t.name
            .kind
            .force(target.difficulty, !assault)
            .available(r, player.techs, player.civics);
    let role = |uid| {
        let u = s.units().get(uid)?;
        if u.owner != actor
            || u.tribe != Some(id)
            || u.hp <= 0
            || u.acted_this_turn
            || t.scout == uid
                && (t.report.is_some() && t.returning || t.last_delivery == Some(s.turn()))
        {
            return None;
        }
        force.slot(r.unit(u.kind))
    };
    let bids = raid_bids(s, actor, id);
    if bids.len() != recruits.len() || bids.iter().any(|uid| !recruits.contains(uid)) {
        return None;
    }
    let captures = s.barbarian_captures();
    let mut needed = force.slots.map(|(_, n)| n);
    for (i, &uid) in recruits.iter().enumerate() {
        if recruits[..i].contains(&uid)
            || captures
                .iter()
                .any(|e| e.civilian == uid || e.captor == uid)
        {
            return None;
        }
        let slot = role(uid)?;
        needed[slot] = needed[slot].checked_sub(1)?;
    }
    // XP2 starts the loan pass with empty role vectors. Only a
    // complete second team can replace the first pass and its deficits.
    let mut guards = Vec::new();
    if assault && needed != [0; 4] && !captures.is_empty() {
        let mut unfilled = force.slots.map(|(_, n)| n);
        for uid in player.units_in_slot_order() {
            if captures.iter().any(|e| {
                e.captor == uid && (t.muster.is_none() || e.sequence <= t.expedition_sequence)
            }) && s.units().get(uid).is_some_and(|u| u.escort.is_none())
                && let Some(slot) = role(uid)
                && unfilled[slot] != 0
            {
                guards.push(uid);
                unfilled[slot] -= 1;
            }
        }
        if unfilled == [0; 4] {
            return Some((unfilled, guards));
        }
    }
    // GetMyUnits enumerates the winning team in player slot order.
    let members = if needed == [0; 4] {
        player
            .units_in_slot_order()
            .filter(|id| recruits.contains(id))
            .collect()
    } else {
        Vec::new()
    };
    Some((needed, members))
}

pub(crate) fn recruit(w: &mut WorldMut<'_>, id: TribeId, needed: [u8; 4], members: Vec<UnitId>) {
    let turn = w.state().turn();
    let speed = w.state().game_speed();
    activate_queue(w, id);
    // A full team takes over the guard. A priority-four assault breaks
    // formation immediately. A normal raid marches first, then the
    // civilian exits formation (Standard 43, events 90723 and 91232).
    if needed == [0; 4] {
        let assault = w.state().tribes()[id.index()]
            .muster
            .is_some_and(|m| m.assault);
        for &guard in &members {
            if let Some(pair) = w
                .state()
                .barbarian_captures()
                .iter()
                .find(|e| e.captor == guard)
                .copied()
            {
                if assault
                    && w.state()
                        .escort_group(guard)
                        .members()
                        .any(|id| id == pair.civilian)
                {
                    w.break_escort(pair.civilian);
                }
                w.release_barbarian_capture(pair.civilian);
            }
        }
    }
    w.complete_tribe_muster(id, turn, needed, members, speed);
}

/// A protected ship outside friendly waters leaves its operation.
/// Check position alone before the driver plans any movement.
pub fn at_objective(s: &GameState, actor: PlayerId, id: TribeId) -> bool {
    advance(s, actor, id, None).is_some()
}

/// Raid City (11) and Barbarian City Attack (13, 17). A target move
/// accepts the closest member's one-turn reach. A rally needs the actual
/// formation. In both cases the command supplies no location or timestamp.
pub(crate) fn advance(
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
    queries: Option<&mut crate::movement::SpatialQueries<'_>>,
) -> Option<ExpeditionProgress> {
    let t = s.tribes().get(id.index())?;
    let e = t.expedition.as_ref()?;
    if s.players().get(actor)?.kind != PlayerKind::Barbarian {
        return None;
    }
    match e.progress {
        ExpeditionProgress::Returning => return None,
        ExpeditionProgress::AtTarget { .. } if !t.can_finish_pillage(s.turn(), s.game_speed()) => {
            return None;
        }
        ExpeditionProgress::Recruited if e.assault => {
            return rallied(s, actor, id).then_some(ExpeditionProgress::Assembled);
        }
        _ => {}
    }
    let (radius, next) = if matches!(e.progress, ExpeditionProgress::AtTarget { .. }) {
        (3, ExpeditionProgress::Returning)
    } else {
        (2, ExpeditionProgress::AtTarget { since: s.turn() })
    };
    reaches_target(s, actor, id, e, radius, queries).then_some(next)
}

fn reaches_target(
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
    e: &Expedition,
    radius: u32,
    queries: Option<&mut crate::movement::SpatialQueries<'_>>,
) -> bool {
    let r = s.rules();
    let t = &s.tribes()[id.index()];
    let g = s.board().geometry();
    let goal = e.target.plot;
    let mut nearest = None;
    let mut recruit = None;
    for &uid in &e.members {
        let Some(u) = s.units().get(uid) else {
            return false;
        };
        if u.owner != actor || u.tribe != Some(id) {
            return false;
        }
        if uid == t.scout && t.report.is_some() {
            continue;
        }
        if r.unit(u.kind).flags.paradrop {
            continue;
        }
        let d = g.distance(u.plot, goal);
        if (e.recruited_turn == s.turn() || e.progress == ExpeditionProgress::Assembled)
            && e.recruits.contains(&uid)
        {
            recruit = Some(recruit.map_or(d, |old: u32| old.min(d)));
            continue;
        }
        if nearest.is_none_or(|(_, best)| d < best) {
            nearest = Some((uid, d));
        }
    }
    let Some((uid, distance)) = nearest else {
        return recruit.is_some_and(|d| d <= radius);
    };
    // OperationMoveNode checks current position first. Planning::CanReach
    // with movesRemain=true needs a legal stop on the requested ring.
    // A full target tile blocked the second army in Windows 58, turn 207.
    // New recruits do not verify planned arrival. When the entire team
    // is new, Operation Move promotes only the closest member and tests
    // its actual position. The rally node explicitly validates recruits.
    distance <= radius
        || recruit.is_some_and(|d| d <= radius)
        || queries.is_some_and(|q| {
            q.planning_reach(uid).iter().any(|a| {
                a.turn == 0
                    && a.can_stop
                    && !a.remaining.is_zero()
                    && g.distance(a.plot, goal) == radius
            })
        })
}

// At the assault objective the closest new member verifies on the next
// update if nobody else could verify. Only members outside the connected
// group stay on this request's exclusion list.
pub(crate) fn outside_assault_group(s: &GameState, e: &crate::state::Expedition) -> Vec<UnitId> {
    let g = s.board().geometry();
    let goal = e.target.plot;
    let mut group = Vec::new();
    let mut pending = Vec::new();
    for &id in &e.members {
        let Some(u) = s.units().get(id) else { continue };
        if s.rules().unit(u.kind).flags.paradrop {
            continue;
        }
        if e.recruits.contains(&id) {
            pending.push((id, u.plot));
        } else {
            group.push(u.plot);
        }
    }
    if group.is_empty()
        && let Some((i, _)) = pending
            .iter()
            .enumerate()
            .min_by_key(|(_, (_, p))| g.distance(*p, goal))
    {
        group.push(pending.remove(i).1);
    }
    let count = connected_group(s, &mut group, goal, 2);
    pending
        .into_iter()
        .filter(|&(_, p)| !group[..count].iter().any(|&q| g.distance(p, q) <= 2))
        .map(|(id, _)| id)
        .collect()
}

fn connected_group(s: &GameState, plots: &mut [PlotId], goal: PlotId, spacing: u32) -> usize {
    let g = s.board().geometry();
    let mut connected = 0;
    let mut i = 0;
    let mut from = goal;
    loop {
        for j in connected..plots.len() {
            if g.distance(from, plots[j]) <= spacing {
                plots.swap(connected, j);
                connected += 1;
            }
        }
        if i == connected {
            return connected;
        }
        from = plots[i];
        i += 1;
    }
}

/// Operation Move at a rally point requires a unit within the goal radius
/// and a strict majority connected to the rally by short hops.
pub fn rallied(s: &GameState, actor: PlayerId, id: TribeId) -> bool {
    let r = s.rules();
    let Some(t) = s.tribes().get(id.index()) else {
        return false;
    };
    let Some(e) = &t.expedition else { return false };
    if !s
        .players()
        .get(actor)
        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
    {
        return false;
    }
    let g = s.board().geometry();
    let (radius, spacing) = if e.assault { (2, 2) } else { (1, 4) };
    // The largest stock assault is four melee, three ranged, two siege
    // and one support. Each member may extend the connected chain.
    let mut plots = [PlotId::NONE; 10];
    if e.members.len() > plots.len() {
        return false;
    }
    let mut close = false;
    let mut n = 0;
    for &uid in &e.members {
        let Some(u) = s
            .units()
            .get(uid)
            .filter(|u| u.owner == actor && u.tribe == Some(id))
        else {
            return false;
        };
        if uid == t.scout && t.report.is_some() || r.unit(u.kind).flags.paradrop {
            continue;
        }
        let i = n;
        n += 1;
        plots[i] = u.plot;
        let distance = g.distance(u.plot, t.camp);
        close |= distance <= radius;
    }
    close && 2 * connected_group(s, &mut plots[..n], t.camp, spacing) > n
}

pub(crate) fn return_raid(w: &mut WorldMut<'_>, id: TribeId) {
    if let Some(e) = &w.state().tribes()[id.index()].expedition {
        let target = refresh_target(w.state(), e.target);
        let turn = w.state().turn();
        w.finish_tribe_raid(id, turn, target);
    }
}
