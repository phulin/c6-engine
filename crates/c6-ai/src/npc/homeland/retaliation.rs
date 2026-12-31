//! Free Cities' assaults use the attacking player's first city. The
//! incident and mobilized roster belong to the simulator. Only observed
//! forces, defenses and operation progress belong to this seat.
use super::*;
use c6_core::CityId;
use c6_rules::AttackMode;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownCity {
    id: CityId,
    owner: PlayerId,
    plot: PlotId,
    defense: i32,
    reserve: i32,
}

pub(super) fn observe_cities(v: &PlayerView<'_>, cities: &mut Vec<KnownCity>) {
    cities.clear();
    cities.extend(
        v.retaliation_defenses()
            .map(|(id, owner, plot, defense, reserve)| KnownCity {
                id,
                owner,
                plot,
                defense,
                reserve,
            }),
    );
}

pub(super) fn resistance(
    v: &PlayerView<'_>,
    target: PlotId,
    memory: &[Sighting],
    cities: &[KnownCity],
) -> i32 {
    let nearby =
        |owner, plot| owner != v.actor() && v.is_at_war(owner) && v.distance(plot, target) <= 3;
    let army = memory
        .iter()
        .filter(|s| s.age <= 2 && nearby(s.owner, s.plot))
        .map(|s| strength(v, s))
        .sum::<i32>();
    let mut reserve = None;
    let mut total = army;
    for city in cities.iter().filter(|c| nearby(c.owner, c.plot)) {
        let defense = city.defense;
        total += defense;
        if defense > 0 && reserve.is_none() {
            reserve = Some(city.reserve);
        }
    }
    total + reserve.unwrap_or(0)
}

pub(super) fn recruit(
    v: &PlayerView<'_>,
    ops: &mut Vec<NpcOperation>,
    previous: &[NpcOperation],
    memory: &[Sighting],
    cities: &[KnownCity],
    controllers: &mut Controllers,
    troops: &mut Vec<&Unit>,
    activation: &Activation,
) {
    let mut incidents: Vec<_> = v
        .cities_in_slot_order()
        .filter_map(|(_, home)| {
            let raid = home.identity.independent.as_ref()?.retaliation.as_ref()?;
            if raid.cancelled {
                return None;
            }
            Some((raid.sequence, home, raid))
        })
        .collect();
    incidents.sort_by_key(|&(event, ..)| event);
    let events: Vec<_> = incidents.iter().map(|&(event, ..)| event).collect();
    let slots = controllers.incident_slots(&events);
    incidents.sort_by_key(|&(event, ..)| slots.iter().position(|&(id, _)| id == event));

    // Control::Manager filters the entire player roster by controller,
    // not by the city index used for spawning and disbanding defenders.
    troops.retain(|u| {
        !v.owned_cities().any(|(_, c)| {
            c.identity
                .independent
                .as_ref()
                .and_then(|f| f.retaliation.as_ref())
                .is_some_and(|r| r.members.contains(&u.id))
        })
    });
    for (_, home, raid) in incidents {
        let (origin, arrived, mut waiting) = previous
            .iter()
            .find_map(|op| match op {
                FreeCityAssault {
                    incident,
                    home_city,
                    target_city,
                    rally,
                    at_target,
                    waiting,
                    ..
                } if *incident == raid.sequence
                    && *home_city == home.id
                    && *target_city == raid.city =>
                {
                    Some((*rally, raid.deployed && *at_target, waiting.clone()))
                }
                _ => None,
            })
            .unwrap_or((raid.rally, false, Vec::new()));
        let mut units: Vec<_> = raid
            .members
            .iter()
            .copied()
            .filter(|&id| v.own_unit(id).is_some())
            .collect();
        if !raid.deployed {
            let mut candidates: Vec<_> = troops
                .iter()
                .copied()
                .filter(|u| v.player().can_recruit_assault(v.rules().unit(u.kind)))
                .collect();
            // RecruitToMinimums takes the whole list in player slot
            // order when exactly enough match. With surplus candidates
            // both passes choose nearest first, retaining ties.
            if candidates.len() + units.len() > 2 {
                candidates.sort_by_key(|u| v.distance(origin, u.plot));
            }
            let required = resistance(v, raid.plot, memory, cities);
            let weapon = |id| {
                [AttackMode::Melee, AttackMode::Ranged]
                    .into_iter()
                    .filter_map(|mode| v.observed_weapon(id, mode))
                    .max()
                    .unwrap_or(0)
            };
            let mut recruited: i32 = units.iter().copied().map(weapon).sum();
            // MaxNumber compares against existing team members once,
            // before the strength pass selects from the candidate list.
            for u in candidates {
                if units.len() >= 2 && recruited >= required {
                    break;
                }
                units.push(u.id);
                recruited += weapon(u.id);
            }
        }
        troops.retain(|u| !units.contains(&u.id));
        waiting.retain(|id| units.contains(id));
        let moving = raid.deployed || units.len() >= 2;
        if moving {
            waiting.extend(units.iter().skip(raid.members.len()).copied());
        }
        let eligible = |id: &UnitId| {
            v.own_unit(*id)
                .filter(|u| !v.rules().unit(u.kind).flags.paradrop)
        };
        let nearest = units
            .iter()
            .filter(|id| !waiting.contains(id))
            .filter_map(eligible)
            .min_by_key(|u| v.distance(u.plot, raid.plot));
        let at_target = arrived
            || moving
                && (units
                    .iter()
                    .filter_map(eligible)
                    .any(|u| v.distance(u.plot, raid.plot) <= 2)
                    || nearest.is_some_and(|u| activation.approach(v, u, raid.plot, 2).is_some()));
        if at_target {
            waiting.clear();
        } else if nearest.is_none()
            && let Some(id) = waiting
                .iter()
                .filter_map(eligible)
                .min_by_key(|u| v.distance(u.plot, raid.plot))
                .map(|u| u.id)
        {
            waiting.retain(|&other| other != id);
        }
        let rally = crate::npc::staging::advance(v, origin, raid.plot, &units, None);
        ops.push(FreeCityAssault {
            rally,
            incident: raid.sequence,
            home_city: home.id,
            target_city: raid.city,
            target_plot: raid.plot,
            at_target,
            waiting,
            units,
        });
    }
}

impl crate::npc::MinorSeat {
    pub(in crate::npc) fn review_retaliation(&mut self, v: &PlayerView<'_>) {
        // The controller may lose its target or a member between commands.
        // Revalidate before pending movement, siege and pillage continuations.
        self.operations.retain_mut(|op| match op {
            FreeCityAssault {
                incident,
                home_city,
                target_city,
                units,
                ..
            } => {
                let Some(raid) = v
                    .own_city(*home_city)
                    .and_then(|c| c.identity.independent.as_ref())
                    .and_then(|f| f.retaliation.as_ref())
                else {
                    return false;
                };
                units.retain(|&id| {
                    v.own_unit(id).is_some() && (!raid.deployed || raid.members.contains(&id))
                });
                *incident == raid.sequence && *target_city == raid.city && !raid.cancelled
            }
            _ => false,
        });
        // A removed operation shifts later indices. The authoritative
        // mobilized roster is the completion marker for each city.
        if let crate::npc::tactics::Progress::Mobilize(cursor) = &mut self.activation.progress {
            *cursor = 0;
        }
    }
}
