//! Spaceport projects and expedition travel at standard game speed.
use super::ages::{self, Moment};
use crate::{GameEvent, economy, modifiers, visibility};
use c6_core::{CityId, PlayerId};
use c6_rules::{Channel, CompiledRules, SpaceProject, TargetKind};
use c6_state::{GameState, Player, WorldMut};

pub(crate) fn can_launch(p: &Player, mission: SpaceProject) -> Result<(), &'static str> {
    if p.space.space_stage != mission.required_stage() {
        return Err("space race project out of sequence");
    }
    Ok(())
}

pub(crate) fn complete(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    mission: SpaceProject,
) {
    let state = world.state();
    let owner = state.cities().get(city).unwrap().owner;
    let player = state.players().get(owner).unwrap();
    if can_launch(player, mission).is_err() {
        return;
    }
    // OnProjectCompleted attaches these effects to the city. The player's
    // permanent project history independently gates later projects.
    if matches!(
        mission,
        SpaceProject::Expedition | SpaceProject::LagrangeLaser(_)
    ) {
        world.edit_city(city, |c| {
            c.orbital_speed = c.orbital_speed.saturating_add(1)
        });
    }
    let state = world.state();
    let player = state.players().get(owner).unwrap();
    match mission {
        SpaceProject::LagrangeLaser(_) => {
            let mut p = world.player_mut(owner).unwrap();
            p.space_mut().lagrange_lasers = p.space.lagrange_lasers.saturating_add(1);
            return;
        }
        SpaceProject::TerrestrialLaser => {
            world.edit_city(city, |c| {
                c.terrestrial_lasers = c.terrestrial_lasers.saturating_add(1);
                c.power_demand = c.power_demand.saturating_add(SpaceProject::LASER_POWER);
            });
            return;
        }
        SpaceProject::EarthSatellite => visibility::survey_world(rules, world, owner),
        SpaceProject::MoonLanding => {
            // GrantYieldBasedOnCurrentYieldRate converts to whole culture
            // only after multiplying the live fixed-point science rate.
            let ctx = modifiers::EvalContext::for_player(owner);
            let mut batch = modifiers::YieldBatch::new(rules, state);
            let mut science = i64::from(
                batch
                    .sum(TargetKind::Player, Channel::YieldFlat, &ctx)
                    .science,
            ) * 256
                / 100;
            for &id in &player.cities {
                science += economy::opening_yields(&mut batch, id).income.science;
            }
            let pct = batch
                .sum(TargetKind::Player, Channel::LocalYieldPercent, &ctx)
                .science;
            science += science * i64::from(pct) / 100;
            if player.anarchy.is_none() {
                super::instant_culture(rules, world, owner, ((science * 10 / 256) * 100) as i32);
            }
        }
        SpaceProject::MarsColony | SpaceProject::Expedition => {}
    }
    let stage = mission.required_stage() + 1;
    let world_first = !world
        .state()
        .players()
        .iter()
        .any(|(_, p)| p.space.space_stage >= stage);
    world.player_mut(owner).unwrap().space_mut().space_stage = stage;
    ages::record_with_rules(rules, world, owner, Moment::SpaceMilestone { world_first });
}

/// CITY_IS_POWERED is the only ongoing requirement on ground lasers.
/// Pillaging the port prevents new orders but does not cancel launches.
pub fn speed(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> u16 {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    if p.space.space_stage < 4 {
        return 0;
    }
    let mut speed = p.competition_rewards.expedition_speed;
    for &id in &p.cities {
        let Some(c) = state.cities().get(id) else {
            continue;
        };
        speed = speed.saturating_add(c.orbital_speed);
        if c.terrestrial_lasers > 0 && crate::economy::power::fully_powered(rules, state, c) {
            speed = speed.saturating_add(c.terrestrial_lasers);
        }
    }
    speed
}

/// Player Stats credits the entire rate before city turns. The victory
/// requirement compares against the threshold without capping points.
pub(crate) fn advance(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    let speed = speed(rules, world.state(), actor);
    if speed == 0 {
        return;
    }
    let mut p = world.player_mut(actor).unwrap();
    p.space_mut().expedition_distance = p.space.expedition_distance.saturating_add(speed);
    events.push(GameEvent::ExpeditionAdvanced {
        player: actor,
        distance: p.space.expedition_distance,
        speed,
    });
    if let Some(v) = crate::lifecycle::science(world.state(), actor) {
        world.claim_victory(v);
    }
}
