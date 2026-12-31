//! CityBuild::CalculateDefendersNeeded assigns a unit AI type. A defender
//! remains available for recruitment. Only the defense tree has a station.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StandingArmy(Vec<(CityId, UnitId)>);

impl StandingArmy {
    pub(in crate::npc) fn contains(&self, id: UnitId) -> bool {
        self.0.iter().any(|&(_, member)| member == id)
    }

    pub(in crate::npc) fn assigned_count(&self, v: &PlayerView<'_>) -> i32 {
        self.0
            .iter()
            .filter(|&&(city, id)| {
                !city.is_none() && v.own_unit(id).is_some() && v.own_city(city).is_some()
            })
            .count() as i32
    }

    pub(in crate::npc) fn review(
        &mut self,
        v: &PlayerView<'_>,
        previous: &[NpcOperation],
        controllers: &Controllers,
        patrols: &[Option<crate::npc::tactics::Patrol>],
    ) {
        let park_builder = |u: &Unit| u.charges > 0 && v.rules().unit(u.kind).flags.can_create_park;
        let reserve = v.units_in_slot_order().any(|(_, u)| park_builder(u)) && v.has_park_site();
        self.0.retain(|&(city, id)| {
            (city.is_none() || v.own_city(city).is_some())
                && v.own_unit(id).is_some_and(|u| !reserve || !park_builder(u))
        });
        let strength = |id| v.observed_weapon(id, AttackMode::Melee).unwrap_or_default();
        for (city, c) in v.cities_in_slot_order() {
            // Stock standing army number is one for both minor draws.
            // A population drop alone does not discharge existing defenders.
            let wanted = c.population.isqrt() as usize;
            let mut defenders = v
                .units_in_slot_order()
                .filter_map(|(id, _)| self.0.contains(&(city, id)).then_some(id))
                .collect::<Vec<_>>();
            for (id, u) in v.units_in_slot_order() {
                let d = v.rules().unit(u.kind);
                if self.contains(id)
                    || patrols.iter().flatten().any(|p| p.members.contains(&id))
                    || controllers.refit_owner(id).is_some()
                    || NpcOperation::defender(previous, id)
                    || previous
                        .iter()
                        .any(|op| matches!(op,Assault(f) if f.units.contains(&id)))
                    || !d.is_combat()
                    || d.promotion_class == c6_rules::UnitClass::Recon
                    || !(d.domain == Domain::Land
                        || d.domain == Domain::Sea && v.coastal_city(city))
                    || reserve && park_builder(u)
                {
                    continue;
                }
                if defenders.len() >= wanted {
                    let Some((i, &weakest)) = defenders
                        .iter()
                        .enumerate()
                        .min_by_key(|&(_, &unit)| strength(unit))
                    else {
                        continue;
                    };
                    if strength(weakest) >= strength(id) {
                        continue;
                    }
                    defenders.remove(i);
                    self.0.retain(|&(_, member)| member != weakest);
                }
                defenders.push(id);
                self.0.push((city, id));
            }
        }
    }

    pub(in crate::npc) fn release(&mut self, units: &[UnitId]) {
        self.0.retain(|(_, id)| !units.contains(id));
    }

    // OperationGarrisonCity changes AI type on an incumbent or a swap.
    // It doesn't assign a city index, or change type on vacant entry.
    pub(super) fn station(&mut self, incumbent: UnitId, chosen: UnitId) {
        if incumbent != chosen {
            self.0.retain(|&(_, id)| id != incumbent);
        }
        if !self.contains(chosen) {
            self.0.push((CityId::NONE, chosen));
        }
    }

    pub(super) fn available(
        &self,
        v: &PlayerView<'_>,
        troops: &[&Unit],
        ops: &mut Vec<NpcOperation>,
    ) {
        for (city, c) in v.cities_in_slot_order() {
            let units = troops
                .iter()
                .filter_map(|u| {
                    (self.0.contains(&(city, u.id))
                        || city == v.player().capital && self.0.contains(&(CityId::NONE, u.id)))
                    .then_some(u.id)
                })
                .collect::<Vec<_>>();
            if !units.is_empty() {
                ops.push(DefendHome {
                    home_plot: c.plot,
                    units,
                });
            }
        }
    }
}
