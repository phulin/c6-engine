//! XP2 building costs are paid on project completion.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{City, GameState, Player, ProductionItem, disasters::Reactor};
use c6_core::{BuildingKind, CityId, DistrictKind, PlayerId, ProjectKind};
use c6_rules::{CompiledRules, PlantProject};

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

pub(super) fn register(world: &mut WorldMut<'_>, city: CityId, building: BuildingKind) {
    let rules = world.rules();
    let state = world.state();
    let Some(plant) = state
        .cities()
        .get(city)
        .and_then(|c| super::buildings::district(rules, state, c, building))
    else {
        return;
    };
    let plot = plant.plot;
    world.register_reactor(Reactor {
        city,
        building,
        plot,
        age: 0,
        last_accident_turn: None,
    });
}

pub(super) fn finish(
    world: &mut WorldMut<'_>,

    city_id: CityId,
    owner: PlayerId,
    kind: ProjectKind,
) {
    let rules = world.rules();
    // PostCreateProject increments the owner's count before dispatching
    // completion effects, including on repeated advances and free grants.
    world.record_project(owner, kind);
    if kind == ProjectKind::CourtFestival {
        let s = world.state();
        let p = s.players().get(owner).unwrap();
        let copies = crate::economy::luxuries::inventory(rules, s, p);
        let excess: i32 = rules
            .resources
            .iter()
            .filter(|r| {
                r.class == c6_rules::ResourceClass::Luxury
                    && s.congress()
                        .outcome(crate::state::congress::Target::Luxury(r.kind))
                        != Some(false)
            })
            .map(|r| {
                let c = copies[r.kind.index()];
                (c.domestic - c.exported + c.imported - 1).max(0)
            })
            .sum();
        let amount = s.game_speed().adjust(50 * excess);
        if amount > 0 {
            crate::progression::instant_culture(world, owner, amount * 100);
            for i in 0..world.state().players().slot_count() {
                let other = PlayerId::new(i as u32);
                if other != owner
                    && world
                        .state()
                        .players()
                        .get(other)
                        .is_some_and(|p| p.kind == crate::state::PlayerKind::Major && p.alive)
                {
                    crate::progression::culture::credit(
                        world,
                        owner,
                        other,
                        i64::from(amount) * 256,
                    );
                }
            }
        }
    }
    let pdef = rules.project(kind);
    if let Some((_, product)) = rules.industry.as_ref().and_then(|mode| mode.product(kind)) {
        super::products::finish(world, city_id, product);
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
        super::completion_yields(world, city_id, c6_rules::SpaceProject::ROCKET_COST, false);
        world.record_building_construction(owner);
        crate::diplomacy::agendas::structure(world, city_id);
    }
    if rules
        .leader(world.state().players().get(owner).and_then(|p| p.leader))
        .and_then(|l| l.move_capital_project)
        == Some(kind)
    {
        crate::lifecycle::move_capital(world, owner, city_id);
    }
    if let Some((amount, favor)) = pdef.recapture {
        crate::climate::recapture(world, owner, amount, favor);
    }
    if let Some(activity) = &pdef.activity {
        crate::economy::production::award_points(world, owner, activity);
    }
    if let Some(project) = pdef.weapon {
        if let c6_rules::WeaponProject::Unlock(device) = project
            && world
                .state()
                .players()
                .get(owner)
                .is_some_and(|p| !p.arsenal.weapon_programs[device as usize])
        {
            crate::progression::ages::record(
                world,
                owner,
                crate::progression::ages::Moment::WeaponsProgram,
            );
        }
        match project {
            c6_rules::WeaponProject::Unlock(device) => world.unlock_weapon_program(owner, device),
            c6_rules::WeaponProject::Produce(device, _) => world.grant_weapon(owner, device),
        }
    }
    if matches!(pdef.weapon, Some(c6_rules::WeaponProject::Produce(..))) {
        // AdjustPlayerWMDCount reports the grant, never the stockpile.
        gossip::notify(world, Gossip::WeaponBuilt(1), owner, None);
    }
    if pdef.completion_loyalty != 0 {
        world.change_city_loyalty(city_id, i32::from(pdef.completion_loyalty) * 256);
        crate::diplomacy::loyalty::refresh_trend(world, city_id);
    }
    if let Some(mission) = pdef.space {
        // GameEffects handles OnProjectAdvancedInCity before gossip.
        // Survey discoveries and Culture-funded civics have their own news.
        crate::progression::space::complete(world, city_id, mission);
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
                crate::diplomacy::agendas::structure(world, city_id);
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
                    world.reset_reactor_age(i);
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
                        crate::diplomacy::agendas::structure(world, city_id);
                        world.remove_city_building(city_id, kind);
                    }
                }
                super::finish_funded(world, city_id, ProductionItem::Building(create));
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
