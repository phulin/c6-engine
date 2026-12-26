//! Weighted mission results and counterspy interventions.
use super::{
    Channel, CompiledRules, Effect, Mission, Outcome, Player, PlayerId, Spy, Station, StockIds,
    WorldMut, bonus, district, effects, offer_promotion,
};

fn home_bonus(rules: &CompiledRules, player: &Player, offensive: bool) -> i32 {
    player
        .espionage
        .spies
        .iter()
        .flatten()
        .filter(|spy| {
            spy.station.is_some_and(|s| {
                s.owner == player.id && !s.assignment.is_some_and(|a| a.mission == Mission::Travel)
            })
        })
        .flat_map(|&spy| effects(rules, spy))
        .map(|e| match e {
            Effect::GlobalOffense(n) if offensive => i32::from(n),
            Effect::GlobalDefense(n) if !offensive => i32::from(n),
            _ => 0,
        })
        .sum()
}

// XP2 chooses a weighted result in ascending order with a single RNG draw.
// The cumulative distribution is the number of ordered 3d6 rolls at or below n.
pub(super) fn roll(world: &mut WorldMut<'_>) -> i32 {
    const CDF: [u32; 16] = [
        1, 4, 10, 20, 35, 56, 81, 108, 135, 160, 181, 196, 206, 212, 215, 216,
    ];
    let draw = world.gameplay_rng().below(216);
    3 + CDF.partition_point(|&n| n <= draw) as i32
}

pub(super) fn result(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    spy: Spy,
    s: Station,
    mission: Mission,
) -> Outcome {
    let Some(base) = mission.base_roll() else {
        return Outcome::Success;
    };
    let state = world.state();
    let Some(city) = state.cities().get(s.city) else {
        return Outcome::Aborted;
    };
    let target = district(rules, state, s.city, mission)
        .and_then(|id| state.districts().get(id))
        .map_or(city.plot, |d| d.plot);
    let Some(defender) = state.players().get(s.owner) else {
        return Outcome::Aborted;
    };
    let counter = defender
        .espionage
        .spies
        .iter()
        .enumerate()
        .find_map(|(index, entry)| {
            let agent = (*entry)?;
            let at = agent.station?;
            let assignment = at.assignment?;
            let post = match assignment.mission {
                Mission::GuardDistrict(id) => state.districts().get(id)?.plot,
                Mission::Counterspy => state.cities().get(at.city)?.plot,
                _ => return None,
            };
            let adjacent = state.board().geometry().distance(post, target) < 2;
            let entire_city = at.city == s.city
                && effects(rules, agent).any(|e| matches!(e, Effect::Surveillance(_)));
            (adjacent || entire_city).then_some((index, agent, adjacent))
        });
    let offense = effects(rules, spy)
        .map(|e| match e {
            Effect::Offensive(m, n) if m == mission => i32::from(n),
            _ => 0,
        })
        .sum::<i32>();
    let offense = offense
        + 2 * i32::from(
            state
                .congress()
                .outcome(c6_state::congress::Target::Operation(mission))
                == Some(true),
        );
    let defense = counter.map_or(0, |(_, agent, adjacent)| {
        i32::from(agent.rank)
            + 3
            + effects(rules, agent)
                .map(|e| match e {
                    Effect::Counter(n) if mission.seduction_applies() => i32::from(n),
                    Effect::Surveillance(n) if adjacent => i32::from(n),
                    _ => 0,
                })
                .sum::<i32>()
    });
    // The one-hex defense belongs to the target owner, even when the
    // protected district and the Quarter are administered by different cities.
    let quarter = defender
        .cities
        .iter()
        .filter_map(|&id| state.cities().get(id))
        .flat_map(|c| &c.districts)
        .filter_map(|&id| state.districts().get(id))
        .any(|d| {
            d.completed
                && !d.pillaged
                && rules.district(d.kind).role == c6_rules::DistrictRole::DiplomaticQuarter
                && state.board().geometry().distance(d.plot, target) < 2
        });
    let consulate = bonus(rules, state, s.owner, Channel::EncampmentSpyDefense);
    let protected = consulate != 0
        && (city.buildings.iter_ones().any(|i| {
            !city.pillaged_buildings.contains(i)
                && rules.buildings[i].envoy == Some(c6_rules::EnvoyBuilding::Consulate)
        }) || city
            .districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
            .any(|d| {
                let def = rules.district(d.kind);
                d.completed
                    && !d.pillaged
                    && def.replaces.map_or(def, |k| rules.district(k)).role
                        == c6_rules::DistrictRole::Encampment
            }));
    let needed = base + 2 * i32::from(quarter) + consulate * i32::from(protected)
        - i32::from(spy.rank)
        - offense
        - if state
            .players()
            .get(actor)
            .is_some_and(|p| p.espionage.sources_until(s.owner, s.city) > state.turn())
        {
            2
        } else {
            0
        }
        - bonus(rules, state, actor, Channel::SpyOffense)
        - home_bonus(rules, state.players().get(actor).unwrap(), true)
        + bonus(rules, state, s.owner, Channel::SpyDefense)
        + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            Channel::SpyDefense,
            &crate::modifiers::EvalContext::for_city(s.owner, s.city),
        )
        + home_bonus(rules, defender, false)
        + defense;
    let outcome = classify(roll(world), needed);
    // Only a direct interception rewards the agent. The police check on a
    // later escape order has no counterspy attached.
    if matches!(outcome, Outcome::Killed | Outcome::Captured)
        && let Some((index, mut guard, _)) = counter
    {
        if let Some(at) = guard.station.as_mut() {
            at.assignment = None;
        }
        offer_promotion(rules, world, s.owner, ids, &mut guard);
        world.edit_spies(s.owner, |agents| agents[index] = Some(guard));
    }
    outcome
}

fn classify(n: i32, needed: i32) -> Outcome {
    if n >= needed.clamp(8, 18) {
        Outcome::Success
    } else if n >= (needed - 2).clamp(7, 17) {
        Outcome::SuccessMustEscape
    } else if n >= (needed - 3).clamp(6, 16) {
        Outcome::Failure
    } else if n >= (needed - 5).clamp(5, 15) {
        Outcome::MustEscape
    } else if n >= (needed - 7).clamp(4, 14) {
        Outcome::Captured
    } else {
        Outcome::Killed
    }
}
