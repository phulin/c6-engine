//! XP2 EmergencyAlliances, incidents, membership and hostile objectives.
use super::*;
use crate::diplomacy::war;
use c6_core::{CityId, EntityId, ReligionId, UnitId};
use crate::state::{PlayerKind, congress::EmergencyReward};
mod ranking;

pub(super) fn invited(
    s: &GameState,
    key: EmergencyKey,
    id: PlayerId,
    plot: Option<PlotId>,
) -> bool {
    if !key.kind.aid() && s.same_team(id, key.target) {
        return false;
    }
    if key.kind.aid() || key.kind == Kind::Betrayal {
        return true;
    }
    let r = s.diplomacy().get(id, key.target);
    if r.friendship || r.alliance {
        return false;
    }
    let p = s.players().get(id).unwrap();
    match key.kind {
        Kind::Military => plot.is_some_and(|t| {
            p.cities
                .iter()
                .filter_map(|&c| s.cities().get(c))
                .any(|c| s.board().continent(c.plot) == s.board().continent(t))
        }),
        Kind::CityState => {
            // Re-evaluate the city on the recorded plot, including
            // replacement settlements since the initial occupation.
            plot.and_then(|plot| s.city_at_plot(plot))
                .is_some_and(|(_, city)| {
                    let minor = city.original_owner;
                    s.players()
                        .get(minor)
                        .is_some_and(|p| p.kind == PlayerKind::CityState)
                        && s.diplomacy().get(id, minor).max_envoys_sent > 0
                })
        }
        Kind::Religious => p.religion.is_some(),
        _ => true,
    }
}

pub(super) fn valid(s: &GameState, e: &Emergency) -> bool {
    let Some(plot) = e.objective else { return true };
    let Some((_, city)) = s.city_at_plot(plot) else {
        return false;
    };
    e.key.kind == Kind::Religious
        || ((e.key.kind != Kind::CityState || city.owner == e.key.target)
            && city.owner != city.original_owner
            // New city instances initialize the predecessor to the
            // current owner. This includes a loyalty flip to Free Cities.
            && city.owner != city.owner_before_occupation.unwrap_or(city.owner))
}

pub(crate) fn captured(r: &CompiledRules, w: &mut WorldMut<'_>, id: CityId, previous: PlayerId) {
    let s = w.state();
    let city = s.cities().get(id).unwrap();
    let plot = city.plot;
    let target = city.owner;
    // GetPlayersEmergencies includes pending discussions and completed
    // incidents until their lockout expires, even before a vote is cast.
    let military = s.players().get(previous).unwrap().kind == PlayerKind::Major
        && major(s, target)
        && !s
            .congress()
            .emergencies
            .iter()
            .any(|e| e.key.target == previous && e.score(target).is_some())
        && ranking::leads(r, s, target);
    if s.congress()
        .emergencies
        .iter()
        .any(|e| e.objective == Some(plot))
    {
        w.edit_congress(|c| {
            for e in &mut c.emergencies {
                if e.stage == Stage::Active
                    && e.key.target == previous
                    && e.objective == Some(plot)
                    && matches!(e.key.kind, Kind::Military | Kind::Betrayal | Kind::Nuclear)
                {
                    e.success = true
                }
            }
        });
    }
    if military {
        qualify(
            w,
            EmergencyKey {
                kind: Kind::Military,
                target,
            },
            Some(plot),
            Some(previous),
        )
    }
}

// OnLastCityOccupied is a Keep decision. The occupation predecessor can
// differ from the player defeated in the most recent combat.
pub(crate) fn last_occupied(w: &mut WorldMut<'_>, id: CityId, previous: PlayerId) {
    let s = w.state();
    let city = s.cities().get(id).unwrap();
    if city.is_original_capital
        && city.original_owner == previous
        && s.players()
            .get(previous)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
    {
        qualify(
            w,
            EmergencyKey {
                kind: Kind::CityState,
                target: city.owner,
            },
            Some(city.plot),
            Some(previous),
        )
    }
}

// Liberation completes the objective even if the target regains the city
// before the next DoTurn checks its owner.
pub(crate) fn liberated(w: &mut WorldMut<'_>, plot: PlotId) {
    let matches = |e: &Emergency| {
        e.stage == Stage::Active && e.key.kind == Kind::CityState && e.objective == Some(plot)
    };
    if w.state().congress().emergencies.iter().any(matches) {
        w.edit_congress(|c| {
            for e in &mut c.emergencies {
                if matches(e) {
                    e.success = true;
                }
            }
        })
    }
}

pub(crate) fn nuclear(w: &mut WorldMut<'_>, target: PlayerId) {
    qualify(
        w,
        EmergencyKey {
            kind: Kind::Nuclear,
            target,
        },
        None,
        None,
    )
}

pub(crate) fn conversion(w: &mut WorldMut<'_>, id: CityId, before: Option<ReligionId>) {
    let s = w.state();
    if !s.religions().iter().any(|(_, r)| r.holy_city == id) {
        return;
    }
    let c = s.cities().get(id).unwrap();
    let plot = c.plot;
    let owner = c.owner;
    let prior = before.or_else(|| {
        s.congress()
            .last_holy_majorities
            .iter()
            .find(|x| x.0 == plot)
            .map(|x| x.1)
    });
    let Some(new) = c.majority_religion() else {
        if let Some(religion) = before {
            w.edit_congress(|c| {
                c.last_holy_majorities.retain(|x| x.0 != plot);
                c.last_holy_majorities.push((plot, religion))
            })
        }
        return;
    };
    // Two founders can use the same city. Check the current owner's
    // own holy city, even if an earlier founder also used this location.
    if let Some(holy) = s.players().get(owner).and_then(|p| p.religion)
        && prior == Some(holy)
        && new != holy
        && s.religions().get(holy).is_some_and(|r| r.holy_city == id)
        && let Some(r) = s.religions().get(new)
        && r.founder != owner
    {
        qualify(
            w,
            EmergencyKey {
                kind: Kind::Religious,
                target: r.founder,
            },
            Some(plot),
            Some(owner),
        )
    }
}

pub(super) fn activate(
    r: &CompiledRules,
    ids: c6_rules::StockIds,
    w: &mut WorldMut<'_>,
    index: usize,
    events: &mut Vec<GameEvent>,
) {
    let e = &w.state().congress().emergencies[index];
    let target = e.key.target;
    let members = e.entrants.clone();
    for (i, p) in members.iter().enumerate() {
        for q in &members[i + 1..] {
            war::peace(r, w, p.player, q.player, events)
        }
    }
    for p in members {
        if !w.state().is_at_war(p.player, target) {
            war::emergency(r, ids, w, p.player, target, events);
        }
    }
    war::align_minors(r, w, events);
}

/// A second emergency can keep a pair's shared sight and access alive.
/// Treaty rights remain independent of this grant.
pub(super) fn access(r: &CompiledRules, w: &mut WorldMut<'_>) {
    for i in 0..w.state().players().slot_count() {
        let a = PlayerId::from_index(i);
        for j in 0..i {
            let b = PlayerId::from_index(j);
            let s = w.state();
            let open = s.congress().emergencies.iter().any(|e| {
                e.stage == Stage::Active
                    && e.key.kind.armed()
                    && e.score(a).is_some()
                    && e.score(b).is_some()
            });
            if open != s.diplomacy().get(a, b).shared_emergency {
                let shared = crate::visibility::allied_sight(r, s, a, b);
                w.set_emergency_access(a, b, open);
                crate::visibility::grant_pair(r, w, a, b, shared);
                if !open {
                    crate::movement::borders::closed(r, w, a, b);
                    crate::movement::borders::closed(r, w, b, a);
                }
            }
        }
    }
}

pub(super) fn religious_goals(s: &GameState) -> u32 {
    s.game_speed().half(Kind::Religious.duration() as i32) as u32 / 2 + 1
}

pub(super) fn goal(s: &GameState, e: &Emergency) -> (bool, bool) {
    if !major(s, e.key.target) {
        return (true, false);
    }
    if e.entrants.is_empty() || e.forced_failure {
        return (false, true);
    }
    let Some(plot) = e.objective else {
        // FillEmergency leaves an empty (completed) goal list when an
        // armed target has no capital. Aid always has one unfilled goal.
        return (e.key.kind.armed(), false);
    };
    let Some((_, city)) = s.city_at_plot(plot) else {
        return (true, false);
    };
    (
        if e.key.kind == Kind::Religious {
            u32::from(e.progress) >= religious_goals(s)
        } else {
            e.success || city.owner != e.key.target
        },
        false,
    )
}

pub(super) fn score(r: &CompiledRules, s: &GameState, e: &Emergency, id: PlayerId) -> i32 {
    if e.key.kind.aid() {
        return 0;
    }
    let mut units = s
        .players()
        .get(id)
        .unwrap()
        .units
        .iter()
        .filter_map(|&u| s.units().get(u));
    if e.key.kind.armed() {
        return i32::from(
            units.any(|u| {
                r.unit(u.kind).is_combat() && s.board().owner(u.plot) == Some(e.key.target)
            }),
        );
    }
    let Some((city, _)) = e.objective.and_then(|plot| s.city_at_plot(plot)) else {
        return 0;
    };
    units
        .filter(|u| u.religion.is_some() && s.board().city_owner(u.plot) == Some(city))
        .count() as i32
}

pub(crate) fn combat(w: &mut WorldMut<'_>, actor: PlayerId, target: PlayerId) {
    if !w
        .state()
        .congress()
        .emergencies
        .iter()
        .any(|e| e.key.target == target && e.key.kind.armed() && e.accepting_scores())
    {
        return;
    }
    w.edit_congress(|c| {
        for e in &mut c.emergencies {
            if e.key.target == target
                && e.key.kind.armed()
                && e.accepting_scores()
                && let Some(p) = e.entrants.iter_mut().find(|p| p.player == actor)
            {
                p.score = p.score.saturating_add(5)
            }
        }
    })
}

pub(super) fn reward(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    key: EmergencyKey,
    members: Vec<Entrant>,
    success: bool,
) {
    use crate::progression::ages::{Moment, record_with_rules};
    if !success && key.kind == Kind::Religious {
        let sources = w
            .state()
            .players()
            .get(key.target)
            .unwrap()
            .cities_in_slot_order()
            .collect::<Vec<_>>();
        burst(r, w, key.target, &members, sources);
    }
    if success {
        for m in members.iter().filter(|m| m.score != 0) {
            if key.kind == Kind::Religious {
                crate::progression::works::relic(
                    r,
                    w,
                    m.player,
                    UnitId::NONE,
                    crate::state::works::RelicSource::Unspecified,
                )
            }
            super::super::rewards::favor(r, w, m.player, 100);
        }
    } else {
        super::super::rewards::favor(r, w, key.target, 200);
    }
    if key.kind.armed() {
        access(r, w);
    }
    // OnEmergencyEnded follows modifier application and border closure.
    // All surviving winners receive the moment, even with zero score.
    if success {
        for m in &members {
            record_with_rules(r, w, m.player, Moment::EmergencyMember);
        }
    } else {
        record_with_rules(r, w, key.target, Moment::EmergencyTarget);
    }
    w.edit_congress(|c| {
        c.emergency_rewards.push(EmergencyReward {
            key,
            members,
            success,
        })
    });
}

pub(crate) fn envoy_gold(s: &GameState, actor: PlayerId) -> i64 {
    let rate = i64::from(s.congress().emergency_envoy_gold(actor));
    if rate == 0 {
        return 0;
    }
    rate * 100
        * s.players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::CityState)
            .map(|(minor, _)| i64::from(s.effective_envoys(actor, minor)))
            .sum::<i64>()
}

// EmergencyCities keeps observing new settlements after the incident
// expires. Only the new target city becomes a source. Transfers are ignored.
pub(crate) fn founded(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) {
    for i in 0..w.state().congress().emergency_rewards.len() {
        let reward = &w.state().congress().emergency_rewards[i];
        if !reward.success && reward.key.kind == Kind::Religious && reward.key.target == owner {
            burst(r, w, owner, &reward.members.clone(), [city]);
        }
    }
}

// GrantReligiousPressureVersusEmergencyMembers is attached to every target
// city. Overlapping nine-tile radii each apply a separate pressure change.
fn burst(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    target: PlayerId,
    members: &[Entrant],
    sources: impl IntoIterator<Item = CityId>,
) {
    use crate::progression::religion::benefits;
    let s = w.state();
    let p = s.players().get(target).unwrap();
    let Some(faith) = p.religion else { return };
    let religions = members
        .iter()
        .filter_map(|m| s.players().get(m.player)?.religion)
        .collect::<Vec<_>>();
    let cities = s
        .players()
        .iter()
        .flat_map(|(_, p)| p.cities_in_slot_order())
        .collect::<Vec<_>>();
    for source in sources {
        let Some(plot) = w.state().cities().get(source).map(|c| c.plot) else {
            continue;
        };
        for &city in &cities {
            let s = w.state();
            if s.cities()
                .get(city)
                .is_some_and(|c| s.board().geometry().distance(plot, c.plot) <= 9)
            {
                benefits::change(r, w, city, |c| c.add_religion_pressure(faith, 250));
                for &other in &religions {
                    benefits::attributed_change(r, w, city, target, |c| {
                        c.remove_pressure_q8(other, 250 * 256)
                    });
                }
            }
        }
    }
}
