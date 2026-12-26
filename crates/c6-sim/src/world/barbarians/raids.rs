//! Scout sightings, delivery and recruitment for standard-speed outposts.
use c6_core::{PlayerId, PlotId, TribeId, UnitId};
use c6_state::{GameState, PlayerKind, ScoutReport, WorldMut};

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
            || (b.improvement(p).is_none()
                && b.district(p).is_none()
                && s.city_at_plot(p).is_none())
        {
            return;
        }
        let difficulty = player.human_difficulty.unwrap_or_default();
        let first = self.targets.insert(owner.index());
        if (first || c6_rules::barbarians::raid_delay(difficulty) == 0)
            && player.kind == PlayerKind::Major
            && self.report.is_none()
            && s.tribes()[id.index()].report.is_none()
            && let Some(city) = b.city_owner(p).and_then(|cid| s.cities().get(cid))
        {
            self.report = Some(ScoutReport {
                city: city.id,
                plot: city.plot,
                owner,
                difficulty,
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
                .and_then(|p| p.human_difficulty)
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
        && s.board().geometry().distance(u.plot, t.camp) <= 1)
        .then_some(id)
}

pub(crate) fn deliver(w: &mut WorldMut<'_>, id: TribeId) {
    let s = w.state();
    let report = s.tribes()[id.index()]
        .report
        .filter(|r| s.cities().get(r.city).is_some_and(|c| c.owner == r.owner));
    w.edit_tribe(id, |t| {
        t.report = None;
        if let Some(report) = report {
            t.delivered.push(report);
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
    let force =
        t.name
            .kind
            .force(target.difficulty, true)
            .available(r, player.techs, player.civics);
    let mut needed = force.slots.map(|(_, n)| n);
    for (i, &uid) in recruits.iter().enumerate() {
        let u = s.units().get(uid)?;
        if u.owner != actor
            || u.tribe != Some(id)
            || u.hp <= 0
            || u.acted_this_turn
            || recruits[..i].contains(&uid)
            || t.scout == uid && t.report.is_some()
        {
            return None;
        }
        let slot = force.slot(r.unit(u.kind).recruit_tags)?;
        needed[slot] = needed[slot].checked_sub(1)?;
    }
    Some(needed)
}

pub(crate) fn recruit(w: &mut WorldMut<'_>, id: TribeId, needed: [u8; 4]) {
    let turn = w.state().turn();
    w.edit_tribe(id, |t| {
        t.last_recruit = Some(turn);
        let Some(m) = t.muster.take().or_else(|| {
            t.delivered.pop().map(|target| c6_state::Muster {
                target,
                started: turn,
            })
        }) else {
            return;
        };
        if needed != [0; 4] {
            t.needed = needed;
            // The turn limiter evaluates the recruit node before testing
            // expiry. Restoring the ordinary rate does not clear queued tags.
            if turn.saturating_sub(m.started) < 10 {
                t.muster = Some(m);
            }
        }
    });
}
