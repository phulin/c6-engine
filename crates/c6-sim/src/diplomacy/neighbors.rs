//! City locations in historical agendas and the territorial war casus belli.
use crate::WorldMut;
use crate::state::{GameState, PlayerKind, diplomacy::OpinionScore};
use c6_core::{EntityId, PlayerId};
use c6_rules::{
    Leader, Terrain,
    modifier::opinion::Opinion::{self, *},
};

/// AreAdjacentEmpires counts distinct cities of the observer. One
/// opposing center can satisfy the distance test for both of them.
pub(crate) fn adjacent(s: &GameState, owner: PlayerId, other: PlayerId) -> bool {
    let ours = &s.players().get(owner).unwrap().cities;
    let theirs = &s.players().get(other).unwrap().cities;
    let center = |id| s.cities().get(id).unwrap().plot;
    ours.iter()
        .filter(|&&a| {
            theirs
                .iter()
                .any(|&b| s.board().geometry().distance(center(a), center(b)) <= 10)
        })
        .nth(1)
        .is_some()
}

pub(super) fn highlands(s: &GameState, owner: PlayerId, other: PlayerId) -> i32 {
    let b = s.board();
    let observer = s.players().get(owner).unwrap();
    let mut score: i32 = 0;
    for &id in &s.players().get(other).unwrap().cities {
        let center = s.cities().get(id).unwrap().plot;
        let known = &observer.remembered[center.index()];
        if known.district_city != Some(id) || known.owner() != Some(other) {
            continue;
        }
        let near_hills = b.is_hills(center)
            || b.geometry()
                .neighbors_raw(center)
                .into_iter()
                .filter_map(c6_core::PlotId::into_option)
                .filter(|&p| b.is_hills(p))
                .nth(2)
                .is_some();
        score += if near_hills { -3 } else { 3 };
    }
    if score.abs() < 5 {
        0
    } else {
        score.clamp(-25, 25)
    }
}

fn city_share(count: usize, total: usize, coastal: bool) -> [bool; 2] {
    if total < 3 {
        return [false; 2];
    }
    let percent = 100 * count / total;
    let (high, low) = if coastal { (70, 40) } else { (65, 35) };
    [percent > high, percent < low]
}

fn apply(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kinds: [Opinion; 2]) {
    let s = w.state();
    let b = s.board();
    let p = s.players().get(other).unwrap();
    let cities = || p.cities.iter().filter_map(|&id| s.cities().get(id));
    let active = match kinds[0] {
        NeighborWar => return neighbor_war(w, owner, other),
        ContinentAttacked => return big_stick(w, owner, other, ContinentPeaceful),
        HighCoastal | HighMountain => {
            let coastal = kinds[0] == HighCoastal;
            let relevant = cities()
                .filter(|c| {
                    if coastal {
                        b.is_coastal_land(c.plot)
                    } else {
                        b.geometry()
                            .neighborhood(c.plot, 2)
                            .any(|q| b.terrain(q) == Terrain::Mountain)
                    }
                })
                .count();
            city_share(relevant, p.cities.len(), coastal)
        }
        SharedHome => {
            // These tests are independent. An overseas colony can coexist
            // with a capital on the observer's home continent.
            match s.players().get(owner).unwrap().home_continent {
                Some(home) if home != 0 => [
                    p.home_continent == Some(home),
                    cities().any(|c| b.continent(c.plot) != home),
                ],
                _ => [false, false],
            }
        }
        MauryaNeighbor | SixSkyNeighbor => {
            let nearby = adjacent(s, owner, other);
            [nearby, !nearby]
        }
        _ => unreachable!(),
    };
    for (kind, active) in kinds.into_iter().zip(active) {
        update(w, owner, other, kind, active);
    }
}

fn update(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion, active: bool) {
    if w.state().diplomacy().opinion(owner, other, kind).active == active {
        return;
    }
    w.set_opinion(
        owner,
        other,
        kind,
        OpinionScore {
            value: if active { kind.def().amount } else { 0 },
            active,
            turns_since_change: 0,
        },
    );
}

fn neighbor_war(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let partner = s.diplomacy().joint_war_target(other, owner);
    let war = s.players().iter().any(|(id, p)| {
        p.alive
            && p.kind == PlayerKind::Major
            && s.is_at_war(other, id)
            && partner != Some(id)
            && adjacent(s, other, id)
            && !s
                .congress()
                .emergencies
                .iter()
                .find(|e| e.key.target == id && e.stage.current(e.start, e.end, s.turn()))
                .is_some_and(|e| e.score(owner).is_some())
    });
    update(w, owner, other, NeighborWar, war);
    update(w, owner, other, NeighborPeace, !war);
}

// XP2 invalidates Attacked on declarations and Peaceful on peace.
// Only Attacked exempts joint wars, defensive pacts and emergency wars.
fn big_stick(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion) {
    use crate::state::diplomacy::WarCause;
    let s = w.state();
    let d = s.diplomacy();
    let home = s.players().get(owner).unwrap().home_continent;
    let joint = d.joint_war_target(other, owner);
    let initiated = s.players().iter().any(|(id, p)| {
        p.alive
            && p.home_continent == home
            && d.get(other, id).initiated_war.is_some_and(|cause| {
                kind == ContinentPeaceful
                    || (joint != Some(id)
                        && !matches!(cause, WarCause::DefensivePact | WarCause::Emergency))
            })
    });
    let active = if kind == ContinentAttacked {
        initiated
    } else {
        !initiated
            && home.is_some_and(|h| h != 0)
            && s.players().get(other).unwrap().home_continent == home
    };
    update(w, owner, other, kind, active);
}

pub(crate) fn contact(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    if s.players()
        .get(owner)
        .is_some_and(|p| p.leader == Some(Leader::TeddyRoosevelt))
        && s.players()
            .get(other)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        big_stick(w, owner, other, ContinentAttacked);
    }
}

pub(crate) fn war_changed(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        let owner = PlayerId::from_index(i);
        let Some(leader @ (Leader::RobertTheBruce | Leader::TeddyRoosevelt | Leader::Gandhi)) = w
            .state()
            .players()
            .get(owner)
            .filter(|p| p.alive)
            .and_then(|p| p.leader)
        else {
            continue;
        };
        if leader == Leader::Gandhi {
            let s = w.state();
            if s.diplomacy().at_war(a, b) {
                let shared = s
                    .congress()
                    .emergencies
                    .iter()
                    .find(|e| e.key.target == b && e.stage.current(e.start, e.end, s.turn()))
                    .is_some_and(|e| e.score(a).is_some() && e.score(owner).is_some());
                if !shared {
                    w.warmonger_opinion(owner, a, Some(true));
                }
            } else {
                w.warmonger_opinion(owner, a, Some(false));
                w.warmonger_opinion(owner, b, Some(false));
            }
            continue;
        }
        for other in [a, b] {
            let s = w.state();
            let d = s.diplomacy();
            if !d.has_met(owner, other)
                || !s
                    .players()
                    .get(other)
                    .is_some_and(|p| p.kind == PlayerKind::Major)
            {
                continue;
            }
            if leader == Leader::TeddyRoosevelt && d.at_war(a, b) {
                big_stick(w, owner, other, ContinentAttacked);
            } else if d.requirements(owner, other).geography_contact_mature {
                if leader == Leader::RobertTheBruce {
                    neighbor_war(w, owner, other);
                } else {
                    big_stick(w, owner, other, ContinentPeaceful);
                }
            }
        }
    }
}

/// PlayerMetXTurnsAgo becomes permanent on the owner's turn start.
/// Subsequent city events can change the score between activations.
pub(super) fn activate(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    other: PlayerId,
    kinds: [Opinion; 2],
) {
    let s = w.state();
    let d = s.diplomacy();
    let mut req = d.requirements(owner, other);
    let turns = if matches!(kinds[0], HighCoastal | HighMountain) {
        30
    } else {
        10
    };
    if !req.geography_contact_mature
        && d.has_met(owner, other)
        && s.turn().saturating_sub(d.get(owner, other).met_turn) >= turns
    {
        req.geography_contact_mature = true;
        w.set_requirements(owner, other, req);
        apply(w, owner, other, kinds);
    }
}

pub(crate) fn city_changed(w: &mut WorldMut<'_>, player: PlayerId) {
    refresh(w, player, false);
}

pub(crate) fn revived(w: &mut WorldMut<'_>, player: PlayerId) {
    refresh(w, player, true);
}

fn refresh(w: &mut WorldMut<'_>, player: PlayerId, revival: bool) {
    let count = w.state().players().slot_count();
    for index in 0..count {
        let owner = PlayerId::from_index(index);
        let Some(p) = w.state().players().get(owner) else {
            continue;
        };
        let Some(kinds) = p.leader.and_then(c6_rules::Leader::geography_opinions) else {
            continue;
        };
        if !p.alive
            || p.kind != PlayerKind::Major
            || (!revival && matches!(kinds[0], NeighborWar | ContinentAttacked))
        {
            continue;
        }
        for i in 0..count {
            let other = PlayerId::from_index(i);
            if other == owner || (player != owner && player != other) {
                continue;
            }
            let s = w.state();
            if !s
                .players()
                .get(other)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
            {
                continue;
            }
            if s.diplomacy()
                .requirements(owner, other)
                .geography_contact_mature
            {
                apply(w, owner, other, kinds);
            } else if revival {
                activate(w, owner, other, kinds);
            }
        }
    }
}

#[test]
fn city_percentages_require_three_cities_and_exclude_both_thresholds() {
    assert_eq!(city_share(2, 2, true), [false, false]);
    assert_eq!(city_share(7, 10, true), [false, false]);
    assert_eq!(city_share(2, 5, true), [false, false]);
    assert_eq!(city_share(2, 3, false), [true, false]);
    assert_eq!(city_share(1, 3, false), [false, true]);
    assert_eq!(city_share(19, 29, false), [false, false]);
}
