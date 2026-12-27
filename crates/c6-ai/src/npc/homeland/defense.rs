//! Simple City Defense recruits before Garrison City chooses among the
//! controller's own units. Naval and land teams meet their targets separately.
use super::*;

struct Defense<'a> {
    home: PlotId,
    threat: PlotId,
    coastal: bool,
    required: i32,
    members: Vec<&'a Unit>,
}

impl<'a> Defense<'a> {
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
    troops: &mut Vec<&Unit>,
    ops: &mut Vec<NpcOperation>,
    q: &mut SpatialQueries<'_>,
) {
    let mut defenses = Vec::new();
    for h in homes {
        let Some(threat) = h.threat else { continue };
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
            threat,
            coastal: v.coastal_city(h.city.id),
            required,
            members,
        });
    }
    // Reserve all continuing rosters before requesting unassigned units.
    for mut team in defenses {
        team.reinforce(v, troops, Domain::Land);
        if team.coastal {
            team.reinforce(v, troops, Domain::Sea);
        }
        if team.members.is_empty() {
            continue;
        }
        // GetMyUnits visits the owner's unit list, independent of distance.
        team.members
            .sort_by_key(|u| v.player().units.iter().position(|id| *id == u.id));
        reserve_garrison(v, team.home, &mut team.members, ops, q);
        ops.push(Relief {
            home_plot: team.home,
            threat: team.threat,
            units: team.members.into_iter().map(|u| u.id).collect(),
        });
    }
}
