//! Scout sightings, delivery and recruitment for barbarian outposts.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{PlayerId, PlotId, TribeId, UnitId};
use crate::state::{ExpeditionProgress, GameState, PlayerKind, ScoutReport};

/// A unit may reveal several improvements in a single step. Keep the first
/// eligible report in sight traversal order, then commit the cooldowns once.
#[derive(Default)]
pub(crate) struct Sightings {
    targets: c6_core::BitMask64,
    report: Option<ScoutReport>,
}

impl Sightings {
    pub(crate) fn observe(&mut self, s: &GameState, id: TribeId, p: PlotId, owner: PlayerId) {
        let b = s.board();
        let Some(player) = s.players().get(owner) else {
            return;
        };
        if s.turn() < s.raid_allowed_turn(owner) {
            return;
        }
        // The manager throttles sightings by the plot owner's handicap.
        // The initial scouting trigger uses Prince for a computer opponent.
        let difficulty = player.difficulty().unwrap_or_default();
        let t = &s.tribes()[id.index()];
        let first = self.targets.insert(owner.index());
        if (first || c6_rules::barbarians::raid_delay(difficulty) == 0)
            && player.kind == PlayerKind::Major
            && self.report.is_none()
            && t.can_report(s.turn())
            && !s.barbarian_captures().iter().any(|e| e.captor == t.scout)
            && let Some(city) = b.city_owner(p).and_then(|cid| s.cities().get(cid))
            && city.owner == owner
        {
            self.report = Some(ScoutReport {
                city: city.id,
                plot: city.plot,
                owner,
                difficulty: player.human_difficulty.unwrap_or_default(),
            });
        }
    }

    pub(crate) fn apply(self, w: &mut WorldMut<'_>, id: TribeId) {
        if self.report.is_some() {
            w.edit_tribe(id, |t| t.report = self.report);
        }
        // The manager applies the delay even if there was already a
        // scouting mission or the spotted player was a minor.
        for i in self.targets.iter_ones() {
            let owner = PlayerId::new(i as _);
            let s = w.state();
            let difficulty = s
                .players()
                .get(owner)
                .and_then(|p| p.difficulty())
                .unwrap_or_default();
            let allowed = s
                .turn()
                .saturating_add(c6_rules::barbarians::raid_delay(difficulty));
            w.set_raid_cooldown(owner, allowed);
        }
    }
}

pub(crate) fn delivery(s: &GameState, actor: PlayerId, scout: UnitId) -> Option<TribeId> {
    let u = s.units().get(scout)?;
    let id = u.tribe?;
    let t = s.tribes().get(id.index())?;
    (u.owner == actor
        && s.players().get(actor)?.kind == PlayerKind::Barbarian
        && t.scout == scout
        && t.report.is_some()
        && t.last_delivery != Some(s.turn())
        && s.board().geometry().distance(u.plot, t.camp) <= 1)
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
    w.edit_tribe(id, |t| {
        if !assault {
            t.raid_score = 0;
        }
        t.muster = Some(crate::state::Muster {
            target,
            started,
            assault,
        });
    });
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
    let mut start = None;
    w.edit_tribe(id, |t| {
        t.queue_checked = Some(turn);
        let Some(assault) = t.queued_assault() else {
            return;
        };
        let idle = t.can_launch(turn);
        let queue = if assault {
            &mut t.raided
        } else {
            &mut t.delivered
        };
        if let Some(&target) = queue.last() {
            if target.city.is_none() {
                queue.pop();
            } else if idle {
                queue.pop();
                start = Some((target, assault));
            }
        }
    });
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
    w.edit_tribe(id, |t| {
        t.report = None;
        t.last_delivery = Some(turn);
    });
    if let Some(report) = report {
        if ready && w.state().tribes()[id.index()].protection(report.owner) == 0 {
            launch(w, id, report, false);
        } else {
            w.edit_tribe(id, |t| t.delivered.push(report));
        }
    }
}

pub(crate) fn muster(
    r: &c6_rules::CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
    recruits: &[UnitId],
) -> Option<([u8; 4], Vec<UnitId>)> {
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
            || t.scout == uid && (t.report.is_some() || t.last_delivery == Some(s.turn()))
        {
            return None;
        }
        force.slot(r.unit(u.kind).recruit_tags)
    };
    let captures = s.barbarian_captures();
    let mut needed = force.slots.map(|(_, n)| n);
    for (i, &uid) in recruits.iter().enumerate() {
        if recruits[..i].contains(&uid) || captures.iter().any(|e| e.blocks_recruitment(uid, t)) {
            return None;
        }
        let slot = role(uid)?;
        needed[slot] = needed[slot].checked_sub(1)?;
    }
    // A normal raid cannot bid for another controller's guard. The
    // outpost still counts guards against unfilled roles when ordering
    // troops. Standard 43 turns 32–35: one horseman guards a builder,
    // so a second horseman leaves only a horse archer outstanding.
    let mut guards = Vec::new();
    if !assault && needed != [0; 4] && !captures.is_empty() {
        // Standard 46 turns 38–41. The pair still has a march order.
        // Either member can lead it while the other's request is held.
        let marching = |uid| {
            s.units().get(uid).is_some_and(|u| {
                matches!(
                    u.standing_order,
                    crate::state::StandingOrder::MoveTo { .. }
                        | crate::state::StandingOrder::HeldMoveTo { .. }
                        | crate::state::StandingOrder::QueuedMoveTo { .. }
                )
            })
        };
        for uid in player.units_in_slot_order() {
            if captures
                .iter()
                .any(|e| e.captor == uid && !marching(uid) && !marching(e.civilian))
                && let Some(slot) = role(uid)
                && needed[slot] != 0
            {
                guards.push(uid);
                needed[slot] -= 1;
            }
        }
    }
    // GetMyUnits enumerates the winning team in player slot order.
    let members = if needed == [0; 4] {
        player
            .units_in_slot_order()
            .filter(|id| recruits.contains(id) || guards.contains(id))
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
    w.edit_tribe(id, |t| {
        let Some(mut m) = t.muster.take() else { return };
        // TurnLimitDecorator stores the first update, which can follow
        // the launch if the controller did not run in that activation.
        if t.last_recruit.is_none_or(|last| last < m.started) {
            m.started = turn;
        }
        t.last_recruit = Some(turn);
        if needed == [0; 4] && !members.is_empty() {
            t.expedition = Some(crate::state::Expedition {
                target: m.target,
                assault: m.assault,
                members,
                progress: ExpeditionProgress::Recruited,
            });
        } else {
            if t.alive {
                t.needed = needed;
            }
            // The limiter evaluates recruitment before expiry. Restoring
            // the ordinary rate does not clear an outstanding spawn order.
            let limit = if m.assault { 15 } else { 10 };
            if turn.saturating_sub(m.started) < speed.adjust(limit) as u32 {
                t.muster = Some(m);
            }
        }
    });
}

/// A protected ship outside friendly waters leaves its operation.
pub fn can_release_raider(
    r: &c6_rules::CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
    unit: UnitId,
) -> bool {
    use crate::movement::borders::{Territory, territory};
    let Some(u) = s.units().get(unit) else {
        return false;
    };
    let def = r.unit(u.kind);
    u.owner == actor
        && u.tribe == Some(id)
        && s.players()
            .get(actor)
            .is_some_and(|p| p.kind == PlayerKind::Barbarian)
        && def.domain == c6_rules::Domain::Sea
        && def.bombard == 0
        && s.tribes()
            .get(id.index())
            .is_some_and(|t| t.protects_raider(s.turn(), s.game_speed(), u))
        && territory(s, actor, u.plot) != Territory::Friendly
}

/// Check position alone before the driver plans any movement.
pub fn at_objective(
    r: &c6_rules::CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
) -> bool {
    advance(r, s, actor, id, None).is_some()
}

/// Raid City (11) and Barbarian City Attack (13, 17). A target move
/// accepts the closest member's one-turn reach. A rally needs the actual
/// formation. In both cases the command supplies no location or timestamp.
pub(crate) fn advance(
    r: &c6_rules::CompiledRules,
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
            return rallied(r, s, actor, id).then_some(ExpeditionProgress::Assembled);
        }
        _ => {}
    }
    let g = s.board().geometry();
    let goal = e.target.plot;
    let (radius, next) = if matches!(e.progress, ExpeditionProgress::AtTarget { .. }) {
        (3, ExpeditionProgress::Returning)
    } else {
        (2, ExpeditionProgress::AtTarget { since: s.turn() })
    };
    let mut nearest = None;
    for &uid in &e.members {
        let u = s.units().get(uid)?;
        if u.owner != actor || u.tribe != Some(id) {
            return None;
        }
        if uid == t.scout && t.report.is_some() {
            continue;
        }
        // Operation Move omits paratroopers from position verification.
        // When every member is new it promotes the nearest recruit instead.
        if t.last_recruit != Some(s.turn()) && r.unit(u.kind).flags.paradrop {
            continue;
        }
        let d = g.distance(u.plot, goal);
        if nearest.is_none_or(|(_, best)| d < best) {
            nearest = Some((uid, d));
        }
    }
    let (uid, distance) = nearest?;
    // OperationMoveNode checks current position first. Planning::CanReach
    // with movesRemain=true then requires a legal stop on the exact ring.
    // New recruits do not verify planned arrival. When the entire team
    // is new, Operation Move promotes only the closest member and tests
    // its actual position. The rally node explicitly validates recruits.
    if distance <= radius
        || (t.last_recruit != Some(s.turn())
            && queries?.can_reach_ring_with_moves(uid, goal, radius))
    {
        Some(next)
    } else {
        None
    }
}

/// Operation Move at a rally point requires a unit within the goal radius
/// and a strict majority connected to the rally by short hops.
pub fn rallied(r: &c6_rules::CompiledRules, s: &GameState, actor: PlayerId, id: TribeId) -> bool {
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
    let mut connected = 0;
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
        if distance <= spacing {
            plots.swap(connected, i);
            connected += 1;
        }
    }
    if !close {
        return false;
    }
    let mut i = 0;
    while i < connected && 2 * connected <= n {
        for j in connected..n {
            if g.distance(plots[i], plots[j]) <= spacing {
                plots.swap(connected, j);
                connected += 1;
            }
        }
        i += 1;
    }
    2 * connected > n
}

pub(crate) fn return_raid(w: &mut WorldMut<'_>, id: TribeId) {
    if let Some(e) = &w.state().tribes()[id.index()].expedition {
        let target = refresh_target(w.state(), e.target);
        let turn = w.state().turn();
        w.edit_tribe(id, |t| {
            t.expedition = None;
            t.last_recruit = Some(turn);
            t.raided.push(target);
        });
    }
}
