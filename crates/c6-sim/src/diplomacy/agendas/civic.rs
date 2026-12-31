//! Personal civic signal, independent of world era and of other players' research.
use super::*;
use c6_rules::Leader;

fn pool(s: &GameState) -> Vec<RandomAgenda> {
    // Initializer counts even eliminated majors before building the pool.
    RandomAgenda::NATIONALISM
        .into_iter()
        .filter(|&a| {
            let count = s
                .players()
                .iter()
                .filter(|(_, p)| {
                    p.kind == PlayerKind::Major && p.random_agendas().contains(&Some(a))
                })
                .count();
            a.available(s.start_era(), count)
        })
        .collect()
}

/// WeightedVector keeps the original collection order for both sampling
/// and fallback. Leader preferences are scaled against unpreferred rows.
pub(crate) fn draw(
    pool: &[RandomAgenda],
    leader: Leader,
    first: Option<RandomAgenda>,
    mut pick: impl FnMut(usize) -> usize,
) -> Option<RandomAgenda> {
    let bias: usize = pool.iter().map(|a| a.preference(leader)).sum();
    let ordinary = pool.iter().filter(|a| a.preference(leader) == 0).count();
    let weight = |a: RandomAgenda| (a.preference(leader) * ordinary / (100 - bias)).max(1);
    let total = pool.iter().copied().map(weight).sum();
    if total == 0 {
        return None;
    }
    for _ in 0..5 {
        let mut roll = pick(total);
        let selected = pool.iter().copied().find(|&a| {
            let w = weight(a);
            if roll < w {
                return true;
            }
            roll -= w;
            false
        })?;
        if selected.compatible(Some(leader), first) {
            if first == Some(selected) {
                break;
            }
            return Some(selected);
        }
    }
    // XP2 indexes RandomAgendas using the Agendas row. After Naturalist
    // (absent from RandomAgendas) the base rows no longer line up. Stop
    // if the fallback reaches an index beyond the stock random collection.
    use RandomAgenda::*;
    for &row in pool {
        let a = match row {
            Airpower | Cultured | Darwinist | Environmentalist | Ideologue | CityStateProtector
            | Civilized => row,
            NukeLover => Paranoid,
            Technophile => WonderAdvocate,
            _ => return None,
        };
        if a.compatible(Some(leader), first) && first != Some(a) {
            return Some(a);
        }
    }
    None
}

pub(crate) fn nationalism(w: &mut WorldMut<'_>, owner: PlayerId) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    if !p.alive || p.kind != PlayerKind::Major || p.civic_agenda.is_some() {
        return;
    }
    let first = p.opening_agenda;
    let leader = p.leader;
    let chosen = if let Some(input) = p.pending_civic_agenda {
        // An observed selection supplies the outcome, not the unknown RNG
        // history or major AI strategy. Validate against this turn's pool.
        let valid =
            pool(s).contains(&input) && first != Some(input) && input.compatible(leader, first);
        w.set_pending_civic_agenda(owner, None);
        valid.then_some(input)
    } else if let Some(leader) = leader {
        draw(&pool(s), leader, first, |len| w.draw_gameplay_index(len))
    } else {
        None
    };
    let Some(agenda) = chosen else {
        return;
    };
    w.set_civic_agenda(owner, Some(agenda));
    if let Some(kind) = strength::random(agenda) {
        strength::rank(w, owner, kind);
        return;
    }
    // Attaching new effects tests their requirements once. Do not
    // invalidate existing traits or resample other observers.
    let ours = (agenda == RandomAgenda::FunLoving).then(|| happiness(w.state(), owner));
    for i in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(i);
        let s = w.state();
        if other == owner
            || !s
                .players()
                .get(other)
                .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
        {
            continue;
        }
        if let Some(a) = ours {
            let mut req = s.diplomacy().requirements(owner, other);
            req.happiness_lead = a
                .zip(happiness(s, other))
                .and_then(|(a, b)| lead(a, b, 2, 130));
            w.set_requirements(owner, other, req);
        }
        if !w.state().diplomacy().has_met(owner, other) {
            continue;
        }
        match agenda {
            RandomAgenda::Sycophant | RandomAgenda::Sympathizer => w.age_opinion(owner, other),
            RandomAgenda::Exploitative => environment::sample(w, owner, other, Exploitation),
            RandomAgenda::Environmentalist => environment::sample(w, owner, other, Environment),
            RandomAgenda::GreatPersonAdvocate | RandomAgenda::WonderAdvocate => {
                comparisons::attach(w, owner, other, agenda);
            }
            RandomAgenda::CityStateAlly => minors::activate(w, owner, other),
            RandomAgenda::Turtler => {
                let s = w.state();
                if s.turn()
                    .saturating_sub(s.diplomacy().get(owner, other).met_turn)
                    >= 30
                {
                    districts::capitals(w, owner, other);
                }
            }
            _ => sample(w, owner, other, agenda),
        }
    }
}

#[test]
fn civic_agenda_retries_exclusions_but_duplicates_go_directly_to_fallback() {
    use RandomAgenda::*;
    let pool = &RandomAgenda::NATIONALISM;
    let mut attempts = 0;
    let mut choose = |a| {
        draw(pool, Leader::MansaMusa, Some(Sycophant), |bound| {
            assert_eq!(bound, 29);
            attempts += 1;
            pool.iter().position(|&v| v == a).unwrap()
        })
    };
    assert_eq!(choose(Sycophant), Some(Airpower));
    assert_eq!(choose(Sympathizer), Some(Airpower));
    assert_eq!(choose(MoneyGrubber), Some(Airpower));
    assert_eq!(attempts, 11);
    assert_eq!(
        draw(pool, Leader::Gandhi, None, |n| {
            assert_eq!(n, 270);
            6
        }),
        Some(NukeLover)
    );
    assert!(!pool.contains(&Devout));
    assert!(pool.contains(&Industrialist));
    assert!(!Industrialist.compatible(Some(Leader::Kupe), None));
    assert!(!GreatWhiteFleet.compatible(None, Some(Paranoid)));
    assert!(!Zealot.available(c6_rules::Era::Industrial, 0));
    assert!(Darwinist.available(c6_rules::Era::Ancient, 2));
    assert!(!Darwinist.available(c6_rules::Era::Ancient, 3));
}

#[test]
fn depleted_civic_pool_fallback_uses_the_random_collection() {
    use RandomAgenda::*;
    // After seven prior assignments, Airpower, Darwinist and Ideologue
    // can all be capped. Bushido excludes Cultured and Paranoid, and
    // Exploitative excludes Environmentalist. The fallback then looks up
    // indices 16 and 20 in RandomAgendas.
    let remaining: Vec<_> = RandomAgenda::NATIONALISM
        .into_iter()
        .filter(|a| !matches!(a, Airpower | Darwinist | Ideologue))
        .collect();
    assert_eq!(
        draw(&remaining, Leader::Hojo, Some(Exploitative), |_| 0),
        Some(WonderAdvocate)
    );
}
