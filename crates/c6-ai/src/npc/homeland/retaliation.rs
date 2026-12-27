//! Free Cities' assaults use the attacking player's first city. The
//! incident and mobilized roster belong to the simulator. Only observed
//! forces, defenses and operation progress belong to this seat.
use super::*;
use c6_core::CityId;
use c6_rules::{AttackMode, MilitaryFormation};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownCity {
    id: CityId,
    owner: PlayerId,
    plot: PlotId,
    districts: Vec<(PlotId, i32)>,
    militia_base: i32,
}

fn observe_cities(v: &PlayerView<'_>, cities: &mut Vec<KnownCity>) {
    cities.retain_mut(|c| {
        c.districts.retain(|&(p, _)| !v.is_visible(p));
        !v.is_visible(c.plot) || v.visible_owning_city(c.plot) == Some(c.id)
    });
    for city in v
        .iter_visible_foreign_cities()
        .filter(|c| v.is_at_war(c.owner))
    {
        let known = if let Some(known) = cities.iter_mut().find(|c| c.id == city.id) {
            known.owner = city.owner;
            known
        } else {
            cities.push(KnownCity {
                id: city.id,
                owner: city.owner,
                plot: city.plot,
                militia_base: -10,
                districts: Vec::new(),
            });
            cities.last_mut().unwrap()
        };
        for (plot, defense, base) in v.visible_city_defenses(city.id) {
            known.militia_base = base;
            known.districts.push((plot, defense));
        }
    }
}

fn strength(v: &PlayerView<'_>, s: &Sighting) -> i32 {
    let d = v.rules().unit(s.kind);
    let bonus = match s.formation {
        MilitaryFormation::Single => 0,
        MilitaryFormation::Corps => 10,
        MilitaryFormation::Army => 17,
    };
    i32::from(d.melee.max(d.ranged)) + bonus - (f32::from(s.damage) * 10.0 * 0.01) as i32
}

fn resistance(
    v: &PlayerView<'_>,
    target: PlotId,
    memory: &[Sighting],
    cities: &[KnownCity],
) -> i32 {
    let nearby =
        |owner, plot| owner != v.actor() && v.is_at_war(owner) && v.distance(plot, target) <= 3;
    let army = memory
        .iter()
        .filter(|s| s.age <= 2 && nearby(s.owner, s.plot) && v.rules().unit(s.kind).is_combat())
        .map(|s| strength(v, s))
        .sum::<i32>();
    // With no designated enemy, Operation::UpdateEnemyInfo adds one
    // reserve for the first defended city. District.GetBaseDefenseStrength
    // displays that owner's historical melee maximum less the militia penalty.
    let mut reserve = None;
    let mut total = army;
    for city in cities.iter().filter(|c| nearby(c.owner, c.plot)) {
        let defense = city.districts.iter().map(|&(_, s)| s).max().unwrap_or(0);
        total += defense;
        if defense > 0 && reserve.is_none() {
            reserve = cities
                .iter()
                .filter(|c| c.owner == city.owner)
                .map(|c| c.militia_base + 10)
                .max();
        }
    }
    total + reserve.unwrap_or(0)
}

pub(super) fn recruit(
    v: &PlayerView<'_>,
    ops: &mut Vec<NpcOperation>,
    previous: &[NpcOperation],
    memory: &[Sighting],
    cities: &mut Vec<KnownCity>,
    troops: &mut Vec<&Unit>,
    q: &mut SpatialQueries<'_>,
) {
    observe_cities(v, cities);
    let mut openings = 10usize.saturating_sub(
        v.owned_cities()
            .filter_map(|(_, c)| {
                c.identity
                    .independent
                    .as_ref()?
                    .retaliation
                    .as_ref()?
                    .members
                    .as_ref()
            })
            .count(),
    );
    for (_, home) in v.owned_cities() {
        let Some(f) = home.identity.independent.as_deref() else {
            continue;
        };
        let Some(raid) = &f.retaliation else { continue };
        if !v.is_at_war(raid.attacker) {
            continue;
        }
        let mut units = Vec::new();
        if let Some(live) = &raid.members {
            // An operation can continue below its recruitment minimum.
            units.extend(live.iter().copied().filter(|&id| v.own_unit(id).is_some()));
            if units.is_empty() {
                continue;
            }
        } else {
            if openings == 0 {
                continue;
            }
            let mut candidates: Vec<_> = troops
                .iter()
                .copied()
                .filter(|u| {
                    f.roster.contains(&u.id)
                        && v.player().can_recruit_assault(v.rules().unit(u.kind))
                })
                .collect();
            if candidates.len() < 2 {
                continue;
            }
            candidates.sort_by_key(|u| v.distance(home.plot, u.plot));
            let required = resistance(v, raid.plot, memory, cities);
            let mut recruited = 0;
            for u in candidates.into_iter().take(6) {
                if units.len() >= 2 && recruited >= required {
                    break;
                }
                units.push(u.id);
                recruited += [AttackMode::Melee, AttackMode::Ranged]
                    .into_iter()
                    .filter_map(|mode| v.observed_weapon(u.id, mode))
                    .max()
                    .unwrap_or(0);
            }
            units.sort_unstable();
            openings -= 1;
        }
        troops.retain(|u| !units.contains(&u.id));
        let at_target=raid.members.is_some() && previous.iter().any(|op|
            matches!(op,FreeCityAssault{home_city,target_city,at_target:true,..} if *home_city==home.id && *target_city==raid.city))
            || units.iter().filter_map(|&id|v.own_unit(id)).filter(|u|raid.members.is_none() || !v.rules().unit(u.kind).flags.paradrop).min_by_key(|u|v.distance(u.plot,raid.plot))
            .is_some_and(|u|v.distance(u.plot,raid.plot)<=2 || raid.members.is_some() && q.can_reach_ring_with_moves(u.id,raid.plot,2));
        ops.push(FreeCityAssault {
            home_city: home.id,
            target_city: raid.city,
            target_plot: raid.plot,
            at_target,
            units,
        });
    }
}
