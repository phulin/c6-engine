//! Simple City Tree is a persistent priority-two controller. Its districts
//! execute once, in list order, interleaved with one-use production trees.
use super::*;
use crate::npc::production::Event;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct CityPass {
    pending: Option<Vec<(Event, u32)>>,
    district: usize,
    raids_done: bool,
}

impl MinorSeat {
    pub(in crate::npc) fn free_city_trees(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if !self.activation.city_events.raids_done {
            targets.observe(v);
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            let cmd = self
                .fire(v, targets, &mut q)
                .or_else(|| self.retaliate(v, targets, &mut q));
            *scratch = q.into_scratch(None);
            if cmd.is_some() {
                return cmd;
            }
            self.activation.city_events.raids_done = true;
        }
        // Priority-two CityBuild::DoTurn follows the assault. Even
        // cities skipped by the manager can start ordinary production.
        while let Some((id, generation)) = self.activation.city_activations.pop() {
            if let Some(c) = v.own_city(id)
                && c.ownership_generation == generation
                && c.queue.is_empty()
                && let Some(order) = self.queue_next_build(v, id)
            {
                return Some(Command::City(order));
            }
        }
        self.city_events(v)
    }

    pub(in crate::npc) fn city_events(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        let pass = &mut self.activation.city_events;
        let pending = pass.pending.get_or_insert_with(|| {
            let mut tasks = self
                .controllers
                .event_order()
                .filter_map(|event| Some((event, v.own_city(event.city())?.ownership_generation)))
                .collect::<Vec<_>>();
            tasks.reverse();
            tasks
        });
        while let Some(&(event, generation)) = pending.last() {
            if let Some(city) = v
                .own_city(event.city())
                .filter(|c| c.ownership_generation == generation)
            {
                if let Event::Attack(id, _) = event {
                    let known = |id: &UnitId| self.activation.battle.targeted(v, *id);
                    while let Some(&district) = city.districts.get(pass.district) {
                        pass.district += 1;
                        let Some(d) = v.own_district(district) else {
                            continue;
                        };
                        if d.plot == city.plot {
                            if let Some(target) = strike_target(
                                v,
                                Site::City(id),
                                v.iter_legal_city_strikes(id).filter(known),
                            ) {
                                return Some(Command::Combat(CombatOrder::CityStrike {
                                    city: id,
                                    target,
                                }));
                            }
                        } else if let Some(target) = strike_target(
                            v,
                            Site::District(district),
                            v.iter_legal_district_strikes(district).filter(known),
                        ) {
                            return Some(Command::Combat(CombatOrder::DistrictStrike {
                                district,
                                target,
                            }));
                        }
                    }
                } else {
                    self.development.receive_event(v, &self.reviews, event);
                    if let Some(order) = self.development.next_clear(v) {
                        pending.pop();
                        return Some(Command::City(order));
                    }
                }
            }
            pass.district = 0;
            pending.pop();
        }
        None
    }
}
