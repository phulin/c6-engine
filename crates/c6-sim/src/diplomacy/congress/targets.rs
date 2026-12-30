//! Canonical ballot order. World Religion uses a separate tie breaker.
use c6_core::{EntityId, PlayerId, PlotId};
use c6_rules::{CityStateCategory, CompiledRules, Feature, GreatPersonClass, Mission, UnitClass};
use crate::state::{
    GameState,
    congress::{Issue, Target, UnitCost, WorkObject},
};

pub(super) fn map_luxuries<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
) -> impl Iterator<Item = c6_core::ResourceKind> + 'a {
    r.congress_luxuries().filter(|&k| {
        (0..s.board().plot_count()).any(|i| s.board().resource(PlotId::from_index(i)) == Some(k))
    })
}

pub(super) fn all(r: &CompiledRules, s: &GameState, issue: Issue) -> Vec<Target> {
    use Issue::*;
    let era = s.world_era();
    match issue {
        Emergency(key) => vec![Target::Emergency(key)],
        Competition(kind) => vec![Target::Competition(kind)],
        TradeTreaty | ArmsControl | BorderControl | MigrationTreaty | PublicRelations
        | DiplomaticVictory => {
            let wrap: fn(PlayerId) -> Target = match issue {
                TradeTreaty => Target::Trade,
                ArmsControl => Target::Arms,
                BorderControl => Target::Borders,
                MigrationTreaty => Target::Migration,
                PublicRelations => Target::Grievances,
                _ => Target::Player,
            };
            s.players()
                .iter()
                .filter_map(|(id, _)| super::major(s, id).then_some(wrap(id)))
                .collect()
        }
        Luxury => match &s.congress().luxury_targets {
            Some(kinds) => kinds.iter().copied().map(Target::Luxury).collect(),
            None => map_luxuries(r, s).map(Target::Luxury).collect(),
        },
        WorldReligion => s
            .religions()
            .iter()
            .map(|(id, _)| Target::Religion(id))
            .collect(),
        MilitaryAdvisory => {
            use UnitClass::*;
            [
                Recon,
                Melee,
                Ranged,
                Siege,
                AntiCavalry,
                LightCavalry,
                HeavyCavalry,
            ]
            .map(Target::Units)
            .to_vec()
        }
        Patronage => {
            use GreatPersonClass::*;
            [
                General, Admiral, Engineer, Merchant, Prophet, Scientist, Writer, Artist, Musician,
            ]
            .into_iter()
            .filter(|&k| s.great_people().offer(k).is_some())
            .map(Target::GreatPeople)
            .collect()
        }
        MercenaryCompanies => [UnitCost::Production, UnitCost::Gold, UnitCost::Faith]
            .map(Target::Cost)
            .to_vec(),
        HeritageOrganization => {
            use WorkObject::*;
            [
                Sculpture, Portrait, Landscape, Religious, Artifact, Writing, Music, Relic,
            ]
            .map(Target::Heritage)
            .to_vec()
        }
        WorldIdeology => r.congress_governments().map(Target::Government).collect(),
        PublicWorks => r.congress_projects().map(Target::Project).collect(),
        GlobalEnergyTreaty => r.congress_plants().map(Target::PowerPlant).collect(),
        UrbanDevelopment => r
            .congress_districts()
            .filter(|&k| {
                let d = r.district(k);
                d.prereq_civic.is_none_or(|c| r.civic(c).era <= era)
                    && d.prereq_tech.is_none_or(|t| r.tech(t).era <= era)
            })
            .map(Target::District)
            .collect(),
        Sovereignty => CityStateCategory::ALL.map(Target::CityStates).to_vec(),
        DeforestationTreaty => [Feature::Rainforest, Feature::Woods, Feature::Marsh]
            .map(Target::Feature)
            .to_vec(),
        EspionagePact => {
            use Mission::*;
            [
                DisruptRocketry,
                GreatWorkHeist,
                RecruitPartisans,
                SabotageProduction,
                SiphonFunds,
                StealTechBoost,
                FabricateScandal,
                FomentUnrest,
                NeutralizeGovernor,
                BreachDam,
            ]
            .map(Target::Operation)
            .to_vec()
        }
    }
}

pub fn choices(r: &CompiledRules, s: &GameState, actor: PlayerId, issue: Issue) -> Vec<Target> {
    if !super::major(s, actor) || !s.congress().pending(actor).any(|i| i == issue) {
        return vec![];
    }
    available(r, s, actor, issue)
}

pub(super) fn available(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    issue: Issue,
) -> Vec<Target> {
    let mut v = all(r, s, issue);
    v.retain(|t| match *t {
        Target::Trade(id)
        | Target::Arms(id)
        | Target::Borders(id)
        | Target::Migration(id)
        | Target::Grievances(id)
        | Target::Player(id) => actor == id || s.diplomacy().has_met(actor, id),
        _ => true,
    });
    v
}
