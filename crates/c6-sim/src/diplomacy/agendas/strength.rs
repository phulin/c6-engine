//! Black Queen and Great White Fleet can both apply to the same opponent.
//! Their leader and random modifiers keep separate contact thresholds.
use super::*;

fn known(s: &GameState, owner: PlayerId, other: PlayerId, turns: u32) -> bool {
    let d = s.diplomacy();
    d.has_met(owner, other) && s.turn().saturating_sub(d.get(owner, other).met_turn) >= turns
}

fn record(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion, value: i32) {
    w.set_opinion(
        owner,
        other,
        kind,
        OpinionScore {
            value,
            active: value != 0,
            recovery_turns: 0,
        },
    );
}

fn spy_strength(r: &CompiledRules, s: &GameState, id: PlayerId) -> i32 {
    // GetNumUnitsOfType walks the unit collection. Prisoners and traveling spies have
    // records in Espionage but no longer occupy a slot in Units.
    let agents = s
        .players()
        .get(id)
        .unwrap()
        .espionage
        .spies
        .iter()
        .flatten()
        .filter(|spy| spy.on_map())
        .count();
    let access: i32 = s
        .players()
        .iter()
        .filter(|(target, p)| *target != id && p.alive && p.kind == PlayerKind::Major)
        .map(|(target, _)| i32::from(crate::diplomacy::intelligence::visibility(r, s, id, target)))
        .sum();
    10 * agents as i32 + access
}

fn black_queen(scores: &[(PlayerId, i32)], value: i32) -> i32 {
    // A tie must fit entirely within the top or bottom bracket.
    let worst = scores.iter().filter(|(_, n)| *n >= value).count();
    let best = 1 + scores.iter().filter(|(_, n)| *n > value).count();
    if worst * 4 <= scores.len() {
        BlackQueen.def().amount
    } else if best * 4 >= scores.len() * 3 {
        -BlackQueen.def().amount
    } else {
        0
    }
}

pub(super) fn fleet(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion) {
    let s = w.state();
    let (turns, bonus) = match kind {
        Fleet => (30, 4),
        LastVikingKing => (10, 5),
        _ => unreachable!(),
    };
    if !known(s, owner, other, turns) {
        return;
    }
    let p = s.players().get(other).unwrap();
    let b = s.board();
    let coastal = p
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .flat_map(|c| &c.territory)
        .any(|&q| b.owner(q) == Some(other) && b.is_coastal_land(q));
    if !coastal {
        record(w, owner, other, kind, 0);
        return;
    }
    let ours = s.players().get(owner).unwrap().naval_military_strength;
    // Apply returns before setting the value when the observer has no navy.
    if ours == 0 {
        return;
    }
    let theirs = p.naval_military_strength;
    let mut value = if theirs as f32 > 1.2 * ours as f32 {
        bonus
    } else if (theirs as f32) < 0.8 * ours as f32 {
        -bonus
    } else {
        0
    };
    let mut n = 0;
    let mut rank = 1;
    for (_, player) in s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    {
        n += 1;
        rank += i32::from(player.naval_military_strength > theirs);
    }
    if theirs == 0 {
        rank = n;
    }
    let top = 30.0_f32 * 0.01;
    if rank as f32 <= top * n as f32 {
        value += kind.def().amount;
    } else if rank as f32 >= (1.0 - top) * n as f32 {
        value -= kind.def().amount;
    }
    record(w, owner, other, kind, value);
}

pub(crate) fn start(w: &mut WorldMut<'_>, owner: PlayerId) {
    let r = w.rules();
    let s = w.state();
    let player = s.players().get(owner).unwrap();
    let history = player.leader.and_then(c6_rules::Leader::strength_opinion);
    let fleet_kind = if history == Some(LastVikingKing) {
        Some(LastVikingKing)
    } else {
        player
            .random_agendas()
            .contains(&Some(RandomAgenda::GreatWhiteFleet))
            .then_some(Fleet)
    };
    if history.is_none() && fleet_kind.is_none() {
        return;
    }
    let scores: Vec<_> = s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, _)| {
            (
                id,
                if history == Some(BlackQueen) {
                    spy_strength(r, s, id)
                } else {
                    0
                },
            )
        })
        .collect();
    for &(other, value) in &scores {
        if other == owner {
            continue;
        }
        if history == Some(BlackQueen) && known(w.state(), owner, other, 10) {
            record(w, owner, other, BlackQueen, black_queen(&scores, value));
        }
        if let Some(kind) = fleet_kind {
            fleet(w, owner, other, kind);
        }
    }
}

#[test]
fn espionage_ties_take_the_less_extreme_rank() {
    let scores = [1, 2, 3, 3, 4, 6, 7, 7].map(|n| (PlayerId::NONE, n));
    assert_eq!(
        [1, 2, 3, 4, 6, 7].map(|n| black_queen(&scores, n)),
        [-8, -8, 0, 0, 0, 8]
    );
}
