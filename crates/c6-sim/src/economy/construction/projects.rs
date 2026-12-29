//! XP2 building costs are paid on project completion.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::runtime::SimRuntime;
use c6_core::{BuildingKind, CityId, DistrictKind, PlayerId, ProjectKind};
use c6_rules::{CompiledRules, PlantProject};
use c6_state::{City, GameState, Player, ProductionItem, WorldMut, disasters::Reactor};

/// CanAdvance resolves the completed prerequisite before checking damage.
/// A pillaged base district still takes priority over any replacement.
pub(super) fn district_available(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    required: DistrictKind,
) -> bool {
    let completed = city
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| d.completed);
    let selected = if completed.clone().any(|d| d.kind == required) {
        required
    } else {
        let Some(replacement) = player
            .unique_districts
            .iter_ones()
            .filter_map(|i| rules.districts.get(i))
            .find(|d| d.replaces == Some(required))
        else {
            return false;
        };
        replacement.kind
    };
    completed
        .filter(|d| d.kind == selected)
        .any(|d| !d.pillaged && state.fallout(d.plot) == 0)
}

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
    let Some(plant) = state
        .cities()
        .get(city)
        .and_then(|c| super::buildings::district(rules, state, c, building))
    else {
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
    turn: super::CityTurn,
) {
    // PostCreateProject increments the owner's count before dispatching
    // completion effects, including on repeated advances and free grants.
    world.player_mut(owner).unwrap().record_project(kind);
    let pdef = rules.project(kind);
    if let Some((_, product)) = rules.industry.as_ref().and_then(|mode| mode.product(kind)) {
        super::products::finish(rules, world, city_id, product);
    }
    // PostCreateProject completes the internal rocket before signaling
    // the launch. Its removal leaves no venue, score or building gossip.
    // Direct project grants without a construction site have no rocket.
    if pdef.space.is_some()
        && world.state().cities().get(city_id).is_some_and(|c| {
            c.districts.iter().any(|&id| {
                world
                    .state()
                    .districts()
                    .get(id)
                    .is_some_and(|d| d.completed && d.kind == pdef.district)
            })
        })
    {
        super::completion_yields(
            rules,
            world,
            city_id,
            c6_rules::SpaceProject::ROCKET_COST,
            false,
        );
        world
            .player_mut(owner)
            .unwrap()
            .record_building_construction();
        crate::diplomacy::agendas::structure(rules, world, city_id);
    }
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
        use crate::progression::great_people::Settlement;
        let settlement = match turn {
            super::CityTurn::Live => Settlement::Live,
            super::CityTurn::Forecast { .. } => Settlement::Forecast,
        };
        crate::economy::production::award_points(rules, world, owner, activity, settlement);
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
            c.change_loyalty_q8(i32::from(pdef.completion_loyalty) * 256)
        });
        crate::diplomacy::loyalty::refresh_trend(rules, world, city_id);
    }
    if let Some(mission) = pdef.space {
        // GameEffects handles OnProjectAdvancedInCity before gossip.
        // Survey discoveries and Culture-funded civics have their own news.
        crate::progression::space::complete(rules, world, city_id, mission);
        gossip::notify(world, Gossip::SpaceProject(kind), owner, None);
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
                crate::diplomacy::agendas::structure(rules, world, city_id);
                world.remove_city_building(city_id, building);
            }
            PlantProject::Recommission(building) => {
                if let Some(i) = world
                    .state()
                    .climate()
                    .disasters
                    .reactors
                    .iter()
                    .position(|r| r.city == city_id && r.building == building)
                {
                    world.edit_climate(|c| c.disasters.reactors[i].age = 0);
                    world.add_city_building(city_id, building);
                }
            }
            PlantProject::Convert { consume, create } => {
                for kind in consume {
                    if world
                        .state()
                        .cities()
                        .get(city_id)
                        .is_some_and(|c| c.has_building(kind))
                    {
                        crate::diplomacy::agendas::structure(rules, world, city_id);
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
