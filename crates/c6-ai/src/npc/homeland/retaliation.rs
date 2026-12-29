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
    districts: Vec<(PlotId, i32)>,
    militia_base: i32,
}

pub(super) fn observe_cities(v: &PlayerView<'_>, cities: &mut Vec<KnownCity>) {
    cities.retain_mut(|c| {
        c.districts.retain(|&(p, _)| !v.is_visible(p));
        !v.is_visible(c.plot)
            || (v.visible_owning_city(c.plot) == Some(c.id) && v.own_city(c.id).is_none())
    });
    for city in v
        .iter_visible_foreign_cities()
        .filter(|c| v.is_at_war(c.owner))
    {
        let known = if let Some(known) = cities.iter_mut().find(|c| c.id == city.id) {
            if known.owner != city.owner || known.plot != city.plot {
                known.owner = city.owner;
                known.plot = city.plot;
                known.districts.clear();
                known.militia_base = -10;
            }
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
    cities: &[KnownCity],
    controllers: &mut Controllers,
    troops: &mut Vec<&Unit>,
    activation: &Activation,
) {
    let mut incidents: Vec<_> = v
        .cities_in_slot_order()
        .filter_map(|(_, home)| {
            let raid = home.identity.independent.as_ref()?.retaliation.as_ref()?;
            if raid.cancelled || !v.is_at_war(raid.attacker) {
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
                .is_some_and(|r| {
                    r.waiting == Some(u.id) || r.members.as_ref().is_some_and(|m| m.contains(&u.id))
                })
        })
    });
    for (_, home, raid) in incidents {
        let (origin, arrived) = previous
            .iter()
            .find_map(|op| match op {
                FreeCityAssault {
                    incident,
                    home_city,
                    target_city,
                    rally,
                    at_target,
                    ..
                } if *incident == raid.sequence
                    && *home_city == home.id
                    && *target_city == raid.city =>
                {
                    Some((*rally, raid.members.is_some() && *at_target))
                }
                _ => None,
            })
            .unwrap_or((home.plot, false));
        let mut units = Vec::new();
        if let Some(live) = &raid.members {
            // An operation can continue below its recruitment minimum.
            units.extend(live.iter().copied().filter(|&id| v.own_unit(id).is_some()));
        } else {
            let mut candidates: Vec<_> = troops
                .iter()
                .copied()
                .filter(|u| v.player().can_recruit_assault(v.rules().unit(u.kind)))
                .collect();
            // RecruitToMinimums transfers even a short list to the team.
            // The first member stays assigned until another becomes available.
            units.extend(raid.waiting.filter(|&id| v.own_unit(id).is_some()));
            if units.is_empty() && candidates.is_empty() && origin == home.plot {
                continue;
            }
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
        let nearest = units
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .filter(|u| raid.members.is_none() || !v.rules().unit(u.kind).flags.paradrop)
            .min_by_key(|u| v.distance(u.plot, raid.plot));
        let at_target = arrived
            || (raid.members.is_some() || units.len() >= 2)
                && nearest.is_some_and(|u| {
                    v.distance(u.plot, raid.plot) <= 2
                        || raid.members.is_some()
                            && activation.approach(v, u, raid.plot, 2).is_some()
                });
        let rally = crate::npc::staging::advance(v, origin, raid.plot, &units, None);
        ops.push(FreeCityAssault {
            rally,
            incident: raid.sequence,
            home_city: home.id,
            target_city: raid.city,
            target_plot: raid.plot,
            at_target,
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
                    v.own_unit(id).is_some()
                        && raid.members.as_ref().is_none_or(|m| m.contains(&id))
                });
                *incident == raid.sequence
                    && *target_city == raid.city
                    && v.is_at_war(raid.attacker)
                    && !raid.cancelled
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
