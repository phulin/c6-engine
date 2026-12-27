//! Spaceport projects and expedition travel at standard game speed.
use super::ages::{self, Moment};
use crate::{GameEvent, economy, modifiers, visibility};
use c6_core::{CityId, PlayerId};
use c6_rules::{Channel, CompiledRules, DistrictRole, SpaceProject, TargetKind};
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
            // The one-time culture reward uses current science income, including
            // empire-level yields and excluding stored research overflow.
            let mut science = modifiers::sum_yields(
                rules,
                state,
                TargetKind::Player,
                Channel::YieldFlat,
                &modifiers::EvalContext::for_player(owner),
            )
            .science;
            for &id in &player.cities {
                science = science.saturating_add(economy::city_yields(rules, state, id).science);
            }
            let pct = modifiers::sum_yields(
                rules,
                state,
                TargetKind::Player,
                Channel::LocalYieldPercent,
                &modifiers::EvalContext::for_player(owner),
            )
            .science;
            science = science * (100 + pct) / 100;
            super::instant_culture(rules, world, owner, science.saturating_mul(10));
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

/// Orbital stations stay with the launching empire. Ground stations need
/// their host city to power the entire load and keep its spaceport intact.
pub fn speed(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> u16 {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    if p.space.space_stage < 4
        || p.space.expedition_distance >= SpaceProject::distance(state.game_speed())
    {
        return 0;
    }
    let mut speed = 1u16
        .saturating_add(p.space.lagrange_lasers)
        .saturating_add(p.competition_rewards.expedition_speed);
    for &id in &p.cities {
        let Some(c) = state.cities().get(id) else {
            continue;
        };
        if c.terrestrial_lasers > 0
            && crate::economy::power::fully_powered(rules, state, c)
            && c.districts
                .iter()
                .filter_map(|&d| state.districts().get(d))
                .any(|d| {
                    d.completed
                        && !d.pillaged
                        && rules.district(d.kind).role == DistrictRole::Spaceport
                })
        {
            speed = speed.saturating_add(c.terrestrial_lasers);
        }
    }
    speed
}

/// Called once after fuel allocation and before any new launches on this activation.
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
    let limit = SpaceProject::distance(world.state().game_speed());
    let mut p = world.player_mut(actor).unwrap();
    p.space_mut().expedition_distance =
        p.space.expedition_distance.saturating_add(speed).min(limit);
    events.push(GameEvent::ExpeditionAdvanced {
        player: actor,
        distance: p.space.expedition_distance,
        speed,
    });
    if let Some(v) = crate::lifecycle::science(world.state(), actor) {
        world.claim_victory(v);
    }
}
