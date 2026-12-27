//! XP2 building costs are paid on project completion.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::runtime::SimRuntime;
use c6_core::{BuildingKind, CityId, PlayerId, ProjectKind};
use c6_rules::{CompiledRules, PlantProject};
use c6_state::{City, ProductionItem, WorldMut, disasters::Reactor};

pub(super) fn eligible(city: &City, plant: PlantProject) -> Result<(), &'static str> {
    // Projects_XP2.RequiredBuilding checks possession, even if damaged.
    let present = match plant {
        PlantProject::Recommission(kind) | PlantProject::Decommission(kind) => {
            city.has_building(kind)
        }
        PlantProject::Convert { consume, .. } => consume.iter().any(|&k| city.has_building(k)),
    };
    present.then_some(()).ok_or("missing required power plant")
}

pub(super) fn register(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    building: BuildingKind,
) {
    let state = world.state();
    let district = rules.building(building).district;
    let Some(plant) = state.cities().get(city).and_then(|c| {
        c.districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
            .find(|d| {
                d.completed
                    && (d.kind == district || rules.district(d.kind).replaces == Some(district))
            })
    }) else {
        return;
    };
    let plot = plant.plot;
    world.edit_climate(|c| {
        c.disasters.reactors.push(Reactor {
            city,
            building,
            plot,
            age: 0,
            last_accident_turn: None,
        })
    });
}

pub(super) fn finish(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    owner: PlayerId,
    kind: ProjectKind,
) {
    let pdef = rules.project(kind);
    if rules
        .leader(world.state().players().get(owner).and_then(|p| p.leader))
        .and_then(|l| l.move_capital_project)
        == Some(kind)
    {
        crate::lifecycle::move_capital(rules, world, owner, city_id);
    }
    if let Some((amount, favor)) = pdef.recapture {
        crate::climate::recapture(world, owner, amount, favor);
    }
    if let Some(activity) = &pdef.activity {
        crate::economy::production::award_points(rules, world, owner, activity);
    }
    if let Some(project) = pdef.weapon {
        if let c6_rules::WeaponProject::Unlock(device) = project
            && world
                .state()
                .players()
                .get(owner)
                .is_some_and(|p| !p.arsenal.weapon_programs[device as usize])
        {
            crate::progression::ages::record_with_rules(
                rules,
                world,
                owner,
                crate::progression::ages::Moment::WeaponsProgram,
            );
        }
        world.edit_arsenal(owner, |p| match project {
            c6_rules::WeaponProject::Unlock(device) => p.weapon_programs[device as usize] = true,
            c6_rules::WeaponProject::Produce(device, _) => {
                p.weapons[device as usize] = p.weapons[device as usize].saturating_add(1);
            }
        });
    }
    if matches!(pdef.weapon, Some(c6_rules::WeaponProject::Produce(..))) {
        // AdjustPlayerWMDCount reports the grant, never the stockpile.
        gossip::notify(world, Gossip::WeaponBuilt(1), owner, None);
    }
    if pdef.completion_loyalty != 0 {
        world.edit_city(city_id, |c| {
            c.set_loyalty_q8(c.loyalty_q8() + i32::from(pdef.completion_loyalty) * 256)
        });
    }
    if let Some(mission) = pdef.space {
        gossip::notify(world, Gossip::SpaceProject(kind), owner, None);
        crate::progression::space::complete(rules, world, city_id, mission);
    }
    if let Some(plant) = pdef.plant {
        if world
            .state()
            .cities()
            .get(city_id)
            .is_none_or(|c| eligible(c, plant).is_err())
        {
            return;
        }
        match plant {
            PlantProject::Decommission(building) => {
                world.remove_city_building(city_id, building);
            }
            PlantProject::Recommission(building) => {
                if let Some(i) = world
                    .state()
                    .climate()
                    .disasters
                    .reactors
                    .iter()
                    .position(|r| r.city == city_id)
                {
                    world.edit_climate(|c| c.disasters.reactors[i].age = 0);
                } else {
                    register(rules, world, city_id, building);
                }
                world.add_city_building(city_id, building);
            }
            PlantProject::Convert { consume, create } => {
                for kind in consume {
                    if world
                        .state()
                        .cities()
                        .get(city_id)
                        .is_some_and(|c| c.has_building(kind))
                    {
                        world.remove_city_building(city_id, kind);
                    }
                }
                super::finish_funded(
                    rules,
                    world,
                    runtime,
                    city_id,
                    ProductionItem::Building(create),
                );
            }
        }
    }
    // Building costs are paid before the project advances and awards points.
    if pdef.aid_score != 0 {
        crate::diplomacy::congress::emergency::project(world, owner, pdef.aid_score);
    }
    if let Some((event, score)) = pdef.competition {
        world.score_competition(owner, event, score);
    }
}
