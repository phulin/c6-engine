//! Simple City Defense recruits before Garrison City chooses among the
//! controller's own units. Naval and land teams meet their targets separately.
use super::*;

/// Both request inputs are set by CheckForThreat when starting a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Claim {
    slot: usize,
    city: CityId,
    priority: i32,
    value: i32,
}

// City Defense and assault trees share the manager's physical slots.
// CheckForDestroy visits a priority in ascending order, releasing slots
// onto a stack. A change of target keeps the same tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Controllers {
    claims: Vec<Claim>,
    events: Vec<(usize, crate::npc::production::Event)>,
    // Free Cities run independent one-use trees on this same allocator.
    incidents: Vec<(u64, usize)>,
    count: usize,
    free: Vec<usize>,
}

impl Controllers {
    pub(in crate::npc) fn defending(&self) -> bool {
        !self.claims.is_empty()
    }

    pub(in crate::npc) fn create(&mut self) -> usize {
        self.free.pop().unwrap_or_else(|| {
            let slot = self.count;
            self.count += 1;
            slot
        })
    }

    pub(in crate::npc) fn event_order(
        &self,
    ) -> impl Iterator<Item = crate::npc::production::Event> + '_ {
        self.events.iter().map(|&(_, event)| event)
    }
    pub(in crate::npc) fn city_events(
        &mut self,
        active: &[crate::npc::production::Event],
        ops: &[NpcOperation],
    ) -> Vec<crate::npc::production::Event> {
        // Create new trees before CheckForDestroy frees this update's slots.
        for &event in active {
            if !self.events.iter().any(|&(_, e)| e == event) {
                let slot = self.create();
                self.events.push((slot, event));
            }
        }
        self.events.retain(|(_, event)| active.contains(event));
        self.finish(ops);
        self.events.sort_by_key(|&(slot, _)| slot);
        self.events.iter().map(|&(_, event)| event).collect()
    }

    pub(super) fn incident_slots(&mut self, events: &[u64]) -> &[(u64, usize)] {
        self.incidents.retain(|(id, _)| events.contains(id));
        self.finish(&[]);
        for &event in events {
            if !self.incidents.iter().any(|&(id, _)| id == event) {
                let slot = self.create();
                self.incidents.push((event, slot));
            }
        }
        self.incidents.sort_by_key(|&(_, slot)| slot);
        &self.incidents
    }

    pub(in crate::npc) fn finish(&mut self, ops: &[NpcOperation]) {
        for slot in 0..self.count {
            if !self.free.contains(&slot)
                && !self.events.iter().any(|&(i, _)| i == slot)
                && !self.incidents.iter().any(|&(_, i)| i == slot)
                && !self.claims.iter().any(|c| c.slot == slot)
                && !ops
                    .iter()
                    .any(|op| matches!(op, Assault(f) if f.slot == slot))
            {
                self.free.push(slot);
            }
        }
    }
}

/// CityValue for the defending minor's own city. Yield collection
/// truncates each expected yield separately. Resources and works are
/// discounted in Q8 before the final whole-point request comparison.
fn city_value(v: &PlayerView<'_>, c: &City) -> i32 {
    use crate::npc::{tactics::workers, value};
    let y = v.city_yields(c.id);
    let capital = if c.is_original_capital {
        200
    } else if c.id == v.player().capital {
        100
    } else {
        0
    };
    let mut points = 450
        + 50 * i32::from(c.population / 5)
        + capital
        + 80 * v.own_wonder_count(c.id) as i32
        + 7 * (y.production / 100 + y.science / 100 + y.culture / 100);
    // CalculateLoyaltyPerTurnAtPlot assumes the city already belongs
    // to the evaluating player. The city-state identity term is +20.
    let loyalty = 20 + (v.owned_identity_pressure_q8(c.id).unwrap() >> 8);
    if loyalty <= -20 {
        points = 0;
    } else {
        points += 10 * loyalty.min(5);
        let mut penalty = loyalty;
        while penalty < -5 {
            points += 10 * penalty;
            penalty += 5;
        }
    }
    let mut total = points * 256;
    for work in &c.works {
        let (y, t) = work.kind.yield_and_tourism();
        let themed = c6_sim::progression::works::themed(v.rules(), c, work.slot.venue);
        let stream = (value::normalize(y) + 256 * t) * (1 + i32::from(themed));
        total += value::income(
            stream,
            v.game_speed().inverse_q8(512),
            v.game_speed().adjust(100),
        );
    }
    let mut resources = Vec::new();
    for p in v
        .city_radius(c.id)
        .filter(|&p| v.visible_owning_city(p) == Some(c.id))
    {
        if let Some(m) = v.remembered_plot(p)
            && m.resource.is_some()
            && m.improvement.is_some()
            && !m.improvement_pillaged
            && !resources.contains(&m.resource)
        {
            resources.push(m.resource);
        }
    }
    if !resources.is_empty() {
        let (_, cities) = v.income_and_production();
        for k in resources {
            total += workers::resource(v, k, 0, 1, cities.iter().copied());
        }
    }
    total >> 8
}

struct Defense<'a> {
    home: PlotId,
    claim: Claim,
    threat: PlotId,
    coastal: bool,
    required: i32,
    members: Vec<&'a Unit>,
}

impl<'a> Defense<'a> {
    fn recruit(&mut self, v: &PlayerView<'_>, troops: &mut Vec<&'a Unit>) {
        self.reinforce(v, troops, Domain::Land);
        if self.coastal {
            self.reinforce(v, troops, Domain::Sea);
        }
    }

    fn reinforce(&mut self, v: &PlayerView<'_>, troops: &mut Vec<&'a Unit>, domain: Domain) {
        let leader = match domain {
            Domain::Land => v.stock_ids().great_general,
            Domain::Sea => v.stock_ids().great_admiral,
            Domain::Air => unreachable!(),
        };
        let strength = |u: &Unit| {
            [AttackMode::Melee, AttackMode::Ranged]
                .into_iter()
                .filter_map(|m| v.observed_weapon(u.id, m))
                .max()
                .unwrap_or(0)
        };
        let mut missing = self.required
            - self
                .members
                .iter()
                .filter(|u| v.rules().unit(u.kind).domain == domain)
                .map(|u| strength(u))
                .sum::<i32>();
        if missing <= 0 {
            return;
        }
        // MaxNumber tests the existing team when building the candidate list.
        // Both UNITAI_COMBAT and UNITAI_EXPLORE qualify for the land team.
        let can_lead = !self.members.iter().any(|u| u.kind == leader);
        let mut choices = troops
            .iter()
            .copied()
            .filter(|u| {
                let d = v.rules().unit(u.kind);
                d.domain == domain
                    && (d.is_combat() || can_lead && u.kind == leader)
                    && !v.player().unit_obsolete(d)
            })
            .collect::<Vec<_>>();
        choices.sort_by_key(|u| v.distance(self.home, u.plot));
        for u in choices {
            self.members.push(u);
            missing -= strength(u);
            if missing <= 0 {
                break;
            }
        }
        troops.retain(|u| !self.members.iter().any(|m| m.id == u.id));
    }
}

pub(super) fn allocate(
    v: &PlayerView<'_>,
    homes: &[Home<'_>],
    army: &[Sighting],
    cities: &[KnownCity],
    previous: &[NpcOperation],
    priorities: &mut Controllers,
    troops: &mut Vec<&Unit>,
    ops: &mut Vec<NpcOperation>,
    q: &mut SpatialQueries<'_>,
) {
    let mut assaults = previous
        .iter()
        .filter_map(|op| match op {
            Assault(f) => {
                let mut f = f.clone();
                f.refresh(v).then_some(f)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut assigned = troops
        .extract_if(.., |u| assaults.iter().any(|f| f.units.contains(&u.id)))
        .collect::<Vec<_>>();
    let mut defenses = Vec::new();
    // CityBuild starts one tree per threat. The manager visits trees
    // in slot order. Recruit priority is set only at creation.
    let mut priorities_vec = std::mem::take(&mut priorities.claims);
    priorities_vec.retain(|claim| {
        homes
            .iter()
            .any(|h| h.city.id == claim.city && h.threat.is_some())
    });
    for h in homes.iter().filter(|h| h.threat.is_some()) {
        if !priorities_vec.iter().any(|claim| claim.city == h.city.id) {
            priorities_vec.push(Claim {
                slot: priorities.create(),
                city: h.city.id,
                priority: h.priority,
                value: city_value(v, h.city),
            });
        }
    }
    priorities_vec.sort_by_key(|c| c.slot);
    priorities.claims = priorities_vec;
    for &claim in &priorities.claims {
        let h = homes.iter().find(|h| h.city.id == claim.city).unwrap();
        let threat = h.threat.unwrap();
        let home = h.city.plot;
        // A guard alone can be the entire operation. A routine garrison
        // without a Relief entry has no claim on the next defense team.
        let mut members = Vec::new();
        if let Some(Relief { units, .. }) = previous
            .iter()
            .find(|op| matches!(op, Relief { home_plot,.. } if *home_plot == home))
        {
            let guard = previous.iter().find_map(|op| match op {
                Garrison { home_plot, unit } if *home_plot == home => Some(*unit),
                _ => None,
            });
            members.extend(troops.extract_if(.., |u| units.contains(&u.id) || Some(u.id) == guard));
        }
        // The tree sets Already in progress even on its first tick. With
        // no designated enemy, +1 uses this player's peak trained melee.
        let required = retaliation::resistance(v, home, army, cities)
            + i32::from(v.player().highest_melee_strength);
        defenses.push(Defense {
            home,
            claim,
            threat,
            coastal: v.coastal_city(h.city.id),
            required,
            members,
        });
    }
    // Reserve all continuing rosters before requesting unassigned units.
    for index in 0..defenses.len() {
        let tail = &mut defenses[index..];
        let (team, after) = tail.split_first_mut().unwrap();
        team.recruit(v, troops);
        // Control::RecruitUnits requests loans only after exhausting
        // free troops. ReleaseUnits compares with the donor's operation
        // priority (4), not its city's recruitment priority.
        if team.claim.priority >= 3 {
            // Earlier trees have already processed every remaining unit.
            let mut offers = after
                .iter()
                .filter(|d| {
                    team.claim.priority > 4
                        || team.claim.priority == 4 && team.claim.value > d.claim.value
                })
                .flat_map(|d| d.members.iter().copied())
                .filter(|u| u.escort.is_none())
                .collect::<Vec<_>>();
            // Simple City Defense sets Allow Stealing. A locked operation
            // releases only to a strictly higher priority request.
            offers.extend(assigned.iter().copied().filter(|u| {
                u.escort.is_none()
                    && assaults.iter().any(|f| {
                        f.units.contains(&u.id)
                            && (team.claim.priority > 3
                                || !f.locked() && team.claim.value > f.proposal.value_q8 >> 8)
                    })
            }));
            offers.sort_by_key(|u| u.id);
            team.recruit(v, &mut offers);
            assigned.retain(|u| !team.members.iter().any(|m| m.id == u.id));
            for f in &mut assaults {
                f.units
                    .retain(|id| !team.members.iter().any(|m| m.id == *id));
            }
            for donor in after {
                donor
                    .members
                    .retain(|u| !team.members.iter().any(|m| m.id == u.id));
            }
        }
    }
    ops.extend(assaults.into_iter().map(Assault));
    for mut team in defenses {
        if team.members.is_empty() {
            continue;
        }
        // GetMyUnits visits the owner's unit list, independent of distance.
        team.members
            .sort_by_key(|u| v.player().units_in_slot_order().position(|id| id == u.id));
        reserve_garrison(v, team.home, &mut team.members, ops, q);
        ops.push(Relief {
            home_plot: team.home,
            threat: team.threat,
            units: team.members.into_iter().map(|u| u.id).collect(),
        });
    }
}
