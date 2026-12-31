//! Black Queen and Great White Fleet can both apply to the same opponent.
//! Their leader and random modifiers keep separate contact thresholds.
use super::*;

fn spy_strength(s: &GameState, id: PlayerId) -> i32 {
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
        .map(|(target, _)| i32::from(crate::diplomacy::intelligence::visibility(s, id, target)))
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

fn territory(s: &GameState, id: PlayerId) -> impl Iterator<Item = c6_core::PlotId> + '_ {
    s.players()
        .get(id)
        .unwrap()
        .cities
        .iter()
        .filter_map(|&city| s.cities().get(city))
        .flat_map(|c| c.territory.iter().copied())
        .filter(move |&plot| s.board().owner(plot) == Some(id))
}

fn measure(s: &GameState, id: PlayerId, kind: Opinion) -> i32 {
    let p = s.players().get(id).unwrap();
    match kind {
        ArchipelagicState => {
            let points: i32 = p
                .cities
                .iter()
                .map(|&city| {
                    let center = s.cities().get(city).unwrap().plot;
                    match crate::lifecycle::settlement::landmass(s.board(), center, None, 38)
                        .count_ones()
                    {
                        1..=7 => 3,
                        8..=19 => 2,
                        20..=37 => 1,
                        _ => 0,
                    }
                })
                .sum();
            points * 256 / (3 * p.cities.len().max(1) as i32)
        }
        RavenBanner => p.gold_spent_levying,
        CanadianExpeditionary => p.emergencies_joined as i32,
        BlackQueen => spy_strength(s, id),
        Fleet | LastVikingKing => p.naval_military_strength,
        OptimusPrinceps | Expansionist => territory(s, id).count() as i32,
        QueenOfNile | KublaiPax => p.military_strength_without_gold,
        HornChestLoins => p
            .units
            .iter()
            .filter_map(|&uid| s.units().get(uid))
            .map(|u| {
                let def = s.rules().unit(u.kind);
                if def.domain != c6_rules::Domain::Land || !def.is_combat() {
                    return 0;
                }
                match u.formation {
                    c6_rules::MilitaryFormation::Single => 0,
                    c6_rules::MilitaryFormation::Corps => 2,
                    c6_rules::MilitaryFormation::Army => 3,
                }
            })
            .sum(),
        PatronOfArts => p
            .cities
            .iter()
            .map(|&id| s.cities().get(id).unwrap().works.len() as i32)
            .sum(),
        Lawgiver => {
            let total = p
                .cities
                .iter()
                .map(|&cid| {
                    let c = s.cities().get(cid).unwrap();
                    let happiness =
                        economy::amenity_modifiers(economy::city_net_amenities(s, cid)).1;
                    i32::from(c.loyalty) + happiness + 50 * i32::from(c.original_owner != id)
                })
                .sum::<i32>();
            total.checked_div(p.cities.len() as i32).unwrap_or(0)
        }
        Bushido => {
            let rate = economy::treasury::income_with_production(s, id, |_, _, _, _| {});
            ((rate.faith >> 8) + (rate.culture >> 8)).max(1) as i32
        }
        _ => unreachable!(),
    }
}

pub(crate) fn ambiorix(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    if !s
        .players()
        .get(owner)
        .is_some_and(|p| p.leader == Some(Leader::Ambiorix))
        || !s
            .players()
            .get(other)
            .is_some_and(|p| p.kind == PlayerKind::Major && p.alive)
    {
        return;
    }
    let units = |id| {
        s.players()
            .get(id)
            .unwrap()
            .units
            .iter()
            .filter_map(|&u| s.units().get(u))
            .filter(|u| s.rules().unit(u.kind).is_combat())
            .count() as i32
    };
    let steps = ((units(other) - units(owner)) / 5).clamp(-4, 4);
    record(
        w,
        owner,
        other,
        AmbiorixArmy,
        steps * AmbiorixArmy.def().amount,
    );
}

pub(super) fn paranoia(s: &GameState, owner: PlayerId, other: PlayerId) -> i32 {
    let ours = s.players().get(owner).unwrap().military_strength;
    let theirs = s.players().get(other).unwrap().military_strength;
    if theirs as f32 > 1.5 * ours as f32 {
        return -6;
    }
    if 1.5 * theirs as f32 > ours as f32 {
        return 8;
    }
    let near = s.players().get(owner).unwrap().cities.iter().any(|&a| {
        s.players().get(other).unwrap().cities.iter().any(|&b| {
            s.board().geometry().distance(
                s.cities().get(a).unwrap().plot,
                s.cities().get(b).unwrap().plot,
            ) <= 6
        })
    });
    if near { -6 } else { 0 }
}

pub(super) fn random(agenda: RandomAgenda) -> Option<Opinion> {
    match agenda {
        RandomAgenda::GreatWhiteFleet => Some(Fleet),
        RandomAgenda::Expansionist => Some(Expansionist),
        _ => None,
    }
}

pub(crate) fn start(w: &mut WorldMut<'_>, owner: PlayerId) {
    let p = w.state().players().get(owner).unwrap();
    let history = p.leader.and_then(Leader::strength_opinion);
    let agendas = p.random_agendas();
    for kind in history
        .into_iter()
        .chain(agendas.into_iter().flatten().filter_map(random))
    {
        rank(w, owner, kind);
    }
}

// All living majors set the thresholds, even those the observer hasn't met.
pub(super) fn rank(w: &mut WorldMut<'_>, owner: PlayerId, kind: Opinion) {
    let s = w.state();
    let turns = match kind {
        Fleet | Expansionist | KublaiPax => 30,
        _ => 10,
    };
    let majors = || {
        s.players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    };
    if !majors().any(|(id, _)| id != owner && known(s, owner, id, turns)) {
        return;
    }
    let scores: Vec<_> = majors().map(|(id, _)| (id, measure(s, id, kind))).collect();
    let ours = scores.iter().find(|(id, _)| *id == owner).unwrap().1;
    if kind == HornChestLoins && ours == 0 {
        return;
    }
    let n = scores.len();
    for &(other, theirs) in &scores {
        let s = w.state();
        if owner == other || !known(s, owner, other, turns) {
            continue;
        }
        let rank = 1 + scores.iter().filter(|(_, value)| *value > theirs).count();
        let value = match kind {
            ArchipelagicState if s.players().get(other).unwrap().cities.is_empty() => 0,
            ArchipelagicState => island_opinion(theirs, rank, n),
            BlackQueen => black_queen(&scores, theirs),
            HornChestLoins
                if !s
                    .players()
                    .get(other)
                    .unwrap()
                    .has_civic(c6_core::CivicKind::Nationalism) =>
            {
                -3
            }
            HornChestLoins if theirs == 0 => -7,
            // Canadian Expeditionary rewards every participant, regardless of rank.
            CanadianExpeditionary if theirs > 0 => kind.def().amount,
            HornChestLoins | Lawgiver | PatronOfArts | RavenBanner | CanadianExpeditionary => {
                match kind.rank_bracket(rank, n) {
                    Some(High) if theirs > 0 || kind == Lawgiver => kind.def().amount,
                    Some(Low) if kind == HornChestLoins => -7,
                    Some(Low) if kind == Lawgiver && theirs < 100 => -8,
                    Some(Low)
                        if matches!(kind, PatronOfArts | RavenBanner | CanadianExpeditionary)
                            && ours > 0 =>
                    {
                        -kind.def().amount
                    }
                    _ => 0,
                }
            }
            KublaiPax => {
                let military = if rank == 1 {
                    10
                } else if rank as f32 <= 0.33 * n as f32 {
                    5
                } else if rank as f32 >= 0.5 * n as f32 {
                    -5
                } else {
                    0
                };
                let gpt = |id| {
                    let b = economy::treasury::budget(s, id, |_, _| {});
                    (b.total.gold - c6_core::Q8::from_hundredths(b.gold.maintenance).0)
                        .div_euclid(256) as f32
                };
                let (a, b) = (gpt(owner), gpt(other));
                military
                    + if b > 1.25 * a {
                        5
                    } else if b < 0.75 * a {
                        -5
                    } else {
                        0
                    }
            }
            Bushido => {
                let strength = |id| s.players().get(id).unwrap().military_strength;
                let military = 1 + scores
                    .iter()
                    .filter(|(id, _)| strength(*id) > strength(other))
                    .count();
                if military > n / 2 {
                    0
                } else if rank <= n / 2 {
                    8
                } else if n + 1 - rank <= n / 2 {
                    -6
                } else {
                    0
                }
            }
            _ => {
                let fleet = matches!(kind, Fleet | LastVikingKing);
                if fleet && !territory(s, other).any(|plot| s.board().is_coastal_land(plot)) {
                    record(w, owner, other, kind, 0);
                    continue;
                }
                // A landlocked subject clears the score. A lost navy leaves it unchanged.
                if fleet && ours == 0 {
                    continue;
                }
                let rank = if fleet && theirs == 0 { n } else { rank };
                let bonus = if matches!(kind, Fleet | Expansionist) {
                    4
                } else {
                    5
                };
                let top = if fleet { 30.0_f32 * 0.01 } else { 0.25 };
                let mut value = if theirs as f32 > 1.2 * ours as f32 {
                    bonus
                } else if (theirs as f32) < 0.8 * ours as f32 {
                    -bonus
                } else {
                    0
                };
                if rank as f32 <= top * n as f32 {
                    value += kind.def().amount;
                } else if rank as f32 >= (1.0 - top) * n as f32 {
                    value -= kind.def().amount;
                }
                value
            }
        };
        record(w, owner, other, kind, value);
    }
}

fn island_opinion(share: i32, rank: usize, majors: usize) -> i32 {
    let threshold = c6_core::Q8::ticks_i32(20);
    if share < threshold {
        (threshold - share) * 8 / threshold
    } else if rank <= majors / 2 {
        -8 * (majors + 1 - rank) as i32 / majors as i32
    } else {
        0
    }
}

#[test]
fn island_share_switches_to_rank_at_twenty_percent() {
    assert_eq!(island_opinion(0, 4, 4), 8);
    assert_eq!(island_opinion(25, 1, 4), 4);
    assert_eq!(island_opinion(51, 2, 4), -6);
    assert_eq!(island_opinion(51, 3, 4), 0);
}

#[test]
fn espionage_ties_take_the_less_extreme_rank() {
    let scores = [1, 2, 3, 3, 4, 6, 7, 7].map(|n| (PlayerId::NONE, n));
    assert_eq!(
        [1, 2, 3, 4, 6, 7].map(|n| black_queen(&scores, n)),
        [-8, -8, 0, 0, 0, 8]
    );
}
