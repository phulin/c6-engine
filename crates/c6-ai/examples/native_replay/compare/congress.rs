//! Only the individual ballots cross into the simulator. Its agenda,
//! prices, winning resolutions and favor refunds are computed locally.
use super::*;
use c6_sim::{
    diplomacy::congress::choices,
    state::congress::{Resolution, Target, UnitCost, Vote},
};

fn matches(s: &GameState, target: Target, ballot: &crate::archive::ArchivedBallot) -> bool {
    use crate::archive::ArchivedTarget;
    use Target::*;
    use c6_rules::CompetitionKind as C;
    use c6_sim::state::congress::EmergencyKind as E;
    let (name, value) = match ballot.target.as_ref() {
        Some(ArchivedTarget::Name(k)) => (k.as_str(), None),
        Some(ArchivedTarget::Index(i)) => ("", Some(*i)),
        None => ("", None),
    };
    let class = |prefix: &str, kind: String| {
        name.strip_prefix(prefix)
            .is_some_and(|v| v.replace('_', "").eq_ignore_ascii_case(&kind))
    };
    let player = |id| {
        value
            .and_then(|n| u32::try_from(n).ok())
            .is_some_and(|n| seat(n) == id)
    };
    let rules = s.rules();
    match (ballot.issue.as_str(), target) {
        (issue, Emergency(key)) => {
            player(key.target)
                && issue
                    == match key.kind {
                        E::DisasterAid => "WC_EMERGENCY_REQUEST_AID",
                        E::MilitaryAid => "WC_EMERGENCY_MILITARY_AID_REQUEST",
                        E::Military => "WC_EMERGENCY_MILITARY",
                        E::CityState => "WC_EMERGENCY_CITY_STATE",
                        E::Religious => "WC_EMERGENCY_RELIGIOUS",
                        E::Nuclear => "WC_EMERGENCY_NUCLEAR",
                        E::Betrayal => "WC_EMERGENCY_BACKSTAB",
                    }
        }
        (issue, Competition(kind)) => {
            issue
                == match kind {
                    C::NobelLiterature => "WC_EMERGENCY_NOBEL_PRIZE_LITERATURE",
                    C::NobelPeace => "WC_EMERGENCY_NOBEL_PRIZE_PEACE",
                    C::NobelPhysics => "WC_EMERGENCY_NOBEL_PRIZE_PHYSICS",
                    C::ClimateAccords => "WC_EMERGENCY_CLIMATE_ACCORDS",
                    C::WorldGames => "WC_EMERGENCY_WORLD_GAMES",
                    C::SpaceStation => "WC_EMERGENCY_SPACE_STATION",
                    C::WorldsFair => "WC_EMERGENCY_WORLD_FAIR",
                }
        }
        ("WC_RES_BORDER_CONTROL", Borders(id))
        | ("WC_RES_DIPLOVICTORY", Player(id))
        | ("WC_RES_ARMS_CONTROL", Arms(id))
        | ("WC_RES_TRADE_TREATY", Trade(id))
        | ("WC_RES_MIGRATION_TREATY", Migration(id))
        | ("WC_RES_PUBLIC_RELATIONS", Grievances(id)) => player(id),
        ("WC_RES_WORLD_RELIGION", Religion(id)) => s
            .religion_identity(id)
            .is_some_and(|r| class("RELIGION_", format!("{:?}", r.kind()))),
        ("WC_RES_SOVEREIGNTY", CityStates(k)) => class("MINOR_CIV_BONUS_", format!("{k:?}")),
        ("WC_RES_PATRONAGE", GreatPeople(k)) => class("GREAT_PERSON_CLASS_", format!("{k:?}")),
        ("WC_RES_MILITARY_ADVISORY", Units(k)) => class("PROMOTION_CLASS_", format!("{k:?}")),
        ("WC_RES_ESPIONAGE_PACT", Operation(k)) => class("UNITOPERATION_SPY_", format!("{k:?}")),
        ("WC_RES_LUXURY", Luxury(k)) => rules.resource(k).key.eq_ignore_ascii_case(key(name)),
        ("WC_RES_WORLD_IDEOLOGY", Government(k)) => {
            rules.government(k).key.eq_ignore_ascii_case(key(name))
        }
        ("WC_RES_URBAN_DEVELOPMENT", District(k)) => {
            rules.district(k).key.eq_ignore_ascii_case(key(name))
        }
        ("WC_RES_PUBLIC_WORKS", Project(k)) => rules.project(k).key.eq_ignore_ascii_case(key(name)),
        ("WC_RES_GLOBAL_ENERGY_TREATY", PowerPlant(k)) => {
            rules.building(k).key.eq_ignore_ascii_case(key(name))
        }
        ("WC_RES_DEFORESTATION_TREATY", Feature(k)) => matches!(
            (name, k),
            ("FEATURE_FOREST", c6_rules::Feature::Woods)
                | ("FEATURE_JUNGLE", c6_rules::Feature::Rainforest)
                | ("FEATURE_MARSH", c6_rules::Feature::Marsh)
        ),
        ("WC_RES_HERITAGE_ORG", Heritage(k)) => value == Some(k as i64),
        ("WC_RES_MERCENARY_COMPANIES", Cost(k)) => {
            value
                == Some(match k {
                    UnitCost::Production => 1,
                    UnitCost::Gold => 2,
                    UnitCost::Faith => 5,
                })
        }
        _ => false,
    }
}

impl Run {
    pub(super) fn congress(
        &mut self,
        turn: u32,
        ballots: &[crate::archive::ArchivedBallot],
    ) -> Result<()> {
        for ballot in ballots {
            let actor = seat(ballot.owner);
            let state = self.sim.state();
            if state.turn() != turn || state.active_player() != actor {
                return Err(format!(
                    "expected {actor:?} to vote, got {:?} on turn {}",
                    state.active_player(),
                    state.turn()
                )
                .into());
            }
            let target = state
                .congress()
                .pending(actor)
                .flat_map(|issue| choices(state, actor, issue))
                .find(|&t| matches(state, t, ballot))
                .ok_or_else(|| {
                    format!(
                        "unavailable ballot {ballot:?}, agenda {:?}",
                        state.congress().agenda
                    )
                })?;
            let support = ballot.support;
            self.issue(
                actor,
                Command::Vote(Vote {
                    choice: Resolution { target, support },
                    votes: ballot.votes.try_into()?,
                }),
            )?;
        }
        Ok(())
    }
}
