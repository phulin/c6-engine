//! Scout sightings, delivery and recruitment for barbarian outposts.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{PlayerId, PlotId, TribeId, UnitId};
use c6_state::{ExpeditionProgress, GameState, PlayerKind, ScoutReport, WorldMut};

/// A unit may reveal several improvements in a single step. Keep the first
/// eligible report in sight traversal order, then commit the cooldowns once.
#[derive(Default)]
pub(crate) struct Sightings {
    targets: c6_core::BitMask64,
    report: Option<ScoutReport>,
}

impl Sightings {
    pub(crate) fn observe(&mut self, s: &GameState, id: TribeId, p: PlotId) {
        let b = s.board();
        let Some(owner) = b.owner(p) else { return };
        let Some(player) = s.players().get(owner) else {
            return;
        };
        if s.turn() < s.raid_allowed_turn(owner)
            || (b.improvement(p).is_none() && !b.has_structure(p) && s.city_at_plot(p).is_none())
        {
            return;
        }
        // The manager throttles sightings by the plot owner's handicap.
        // The initial scouting trigger uses Prince for a computer opponent.
        let difficulty = player.difficulty().unwrap_or_default();
        let first = self.targets.insert(owner.index());
        if (first || c6_rules::barbarians::raid_delay(difficulty) == 0)
            && player.kind == PlayerKind::Major
            && self.report.is_none()
            && s.tribes()[id.index()].report.is_none()
            && !s
                .barbarian_captures()
                .iter()
                .any(|e| e.captor == s.tribes()[id.index()].scout)
            && s.tribes()[id.index()].last_delivery != Some(s.turn())
            && let Some(city) = b.city_owner(p).and_then(|cid| s.cities().get(cid))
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
        && t.alive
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

pub(crate) fn deliver(w: &mut WorldMut<'_>, id: TribeId) {
    let s = w.state();
    let turn = s.turn();
    let report = s.tribes()[id.index()]
        .report
        .filter(|r| s.cities().get(r.city).is_some_and(|c| c.owner == r.owner))
        .map(|r| refresh_target(s, r));
    w.edit_tribe(id, |t| {
        t.report = None;
        t.last_delivery = Some(turn);
        if let Some(report) = report {
            // OnTurnActivate has already started the older operation.
            // Its Recruit node can run *after* the courier's Notify Owner
            // at the same priority. Keep the old city at the head until
            // MusterRaid consumes it, and the new report next in line.
            if t.muster.is_none() && t.raid_target(turn).is_some() && !t.assembling_assault(turn) {
                t.delivered.insert(t.delivered.len() - 1, report);
            } else {
                t.notified_raid = Some((turn, report.city));
                t.delivered.push(report);
            }
        }
    });
}

pub(crate) fn deficits(
    r: &c6_rules::CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: TribeId,
    recruits: &[UnitId],
) -> Option<[u8; 4]> {
    let player = s.players().get(actor)?;
    if player.kind != PlayerKind::Barbarian {
        return None;
    }
    let t = s.tribes().get(id.index())?;
    let target = t.raid_target(s.turn())?;
    let force = t
        .name
        .kind
        .force(target.difficulty, !t.assembling_assault(s.turn()))
        .available(r, player.techs, player.civics);
    let mut needed = force.slots.map(|(_, n)| n);
    for (i, &uid) in recruits.iter().enumerate() {
        let u = s.units().get(uid)?;
        if u.owner != actor
            || u.tribe != Some(id)
            || u.hp <= 0
            || u.acted_this_turn
            || s.barbarian_captures()
                .iter()
                .any(|e| e.captor == uid || e.civilian == uid)
            || recruits[..i].contains(&uid)
            || t.scout == uid && (t.report.is_some() || t.last_delivery == Some(s.turn()))
        {
            return None;
        }
        let slot = force.slot(r.unit(u.kind).recruit_tags)?;
        needed[slot] = needed[slot].checked_sub(1)?;
    }
    Some(needed)
}

pub(crate) fn recruit(w: &mut WorldMut<'_>, id: TribeId, needed: [u8; 4], members: Vec<UnitId>) {
    let turn = w.state().turn();
    let speed = w.state().game_speed();
    let mut start = None;
    w.edit_tribe(id, |t| {
        t.last_recruit = Some(turn);
        let Some(m) = t.muster.take().or_else(|| {
            let assault = t.assembling_assault(turn);
            let target = if assault {
                t.raided.pop()?
            } else {
                let target = t.delivered.pop()?;
                t.notified_raid = None;
                t.raid_score = 0;
                target
            };
            start = Some((target, assault));
            Some(c6_state::Muster {
                target,
                started: turn,
                assault,
            })
        }) else {
            return;
        };
        if needed == [0; 4] && !members.is_empty() {
            t.expedition = Some(c6_state::Expedition {
                target: m.target,
                assault: m.assault,
                members,
                progress: ExpeditionProgress::Recruited,
            });
        } else {
            t.needed = needed;
            // The limiter evaluates recruitment before expiry. Restoring
            // the ordinary rate does not clear an outstanding spawn order.
            let limit = if m.assault { 15 } else { 10 };
            if turn.saturating_sub(m.started) < speed.adjust(limit) as u32 {
                t.muster = Some(m);
            }
        }
    });
    if let Some((target, assault)) = start {
        let kind = if assault {
            Gossip::Invasion(target.city)
        } else {
            Gossip::Raid(target.city)
        };
        gossip::notify(w, kind, target.owner, None);
    }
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
    if !t.alive || s.players().get(actor)?.kind != PlayerKind::Barbarian {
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
    if !t.alive
        || !s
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
