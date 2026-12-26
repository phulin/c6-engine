//! Great Person action requirements and permanent effects in Gathering Storm.
use crate::{DistrictRole as D, Era, ModifierDef, Predicate, Ruleset, StockIds};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Legacy {
    Libraries,
    Universities,
    Laboratories,
    LandHealing,
    ArtifactTourism,
    SpaceProduction,
    FreePersonPoints,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surrounding {
    Mountain,
    NaturalWonder,
    Rainforest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Any,
    District(D),
    Near(Surrounding),
    SpaceProject,
    Artifacts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Technology {
    Mathematics,
    Chemistry,
    Computers,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Building {
    Library,
    University,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Eurekas(Era, Era, u8),
    Inspirations(Era, Era, u8),
    AllEurekas(Era),
    Eureka(Technology),
    Grant(Building),
    Retire(Legacy),
    Faith(i32),
    AdjacencyScience,
    SurroundingScience(i32),
    ArtifactScience(i32),
    Production(i32),
    RevealOil,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub site: Site,
    pub effects: &'static [Effect],
}

impl super::Individual {
    pub fn action(&self) -> Option<Action> {
        use Effect::*;
        use Era::*;
        use Legacy::*;
        use Site::*;
        use Surrounding::*;
        let campus = District(D::Campus);
        let (site, effects): (Site, &'static [Effect]) = match self.key {
            "aryabhata" => (campus, &[Eurekas(Classical, Medieval, 3)]),
            "euclid" => (
                campus,
                &[
                    Eurekas(Medieval, Medieval, 1),
                    Eureka(Technology::Mathematics),
                ],
            ),
            "hypatia" => (campus, &[Grant(Building::Library), Retire(Libraries)]),
            "abu_al_qasim_al_zahrawi" => (
                Any,
                &[Eurekas(Medieval, Renaissance, 1), Retire(LandHealing)],
            ),
            "hildegard_of_bingen" => (District(D::HolySite), &[AdjacencyScience, Faith(100)]),
            "omar_khayyam" => (
                campus,
                &[
                    Eurekas(Medieval, Renaissance, 2),
                    Inspirations(Medieval, Renaissance, 1),
                ],
            ),
            "galileo_galilei" => (Near(Mountain), &[SurroundingScience(250)]),
            "isaac_newton" => (
                campus,
                &[
                    Grant(Building::Library),
                    Grant(Building::University),
                    Retire(Universities),
                ],
            ),
            "emilie_du_chatelet" => (campus, &[Eurekas(Renaissance, Industrial, 3)]),
            "james_young" => (campus, &[RevealOil, Eurekas(Industrial, Modern, 2)]),
            "charles_darwin" => (Near(NaturalWonder), &[SurroundingScience(500)]),
            "dmitri_mendeleev" => (
                campus,
                &[
                    Eurekas(Industrial, Industrial, 1),
                    Eureka(Technology::Chemistry),
                ],
            ),
            "alan_turing" => (
                campus,
                &[Eurekas(Modern, Modern, 1), Eureka(Technology::Computers)],
            ),
            "albert_einstein" => (campus, &[Retire(Laboratories), Eurekas(Modern, Atomic, 1)]),
            "alfred_nobel" => (
                campus,
                &[Eurekas(Modern, Atomic, 1), Retire(FreePersonPoints)],
            ),
            "janaki_ammal" => (Near(Rainforest), &[SurroundingScience(400)]),
            "mary_leakey" => (Artifacts, &[Retire(ArtifactTourism), ArtifactScience(350)]),
            "erwin_schrodinger" => (campus, &[Eurekas(Atomic, Information, 3)]),
            "abdus_salam" => (campus, &[AllEurekas(Information)]),
            "carl_sagan" => (SpaceProject, &[Production(3000)]),
            "stephanie_kwolek" => (District(D::Spaceport), &[Retire(SpaceProduction)]),
            _ => return None,
        };
        Some(Action { site, effects })
    }
    pub fn adjacent_healing(&self) -> i16 {
        match self.key {
            "abu_al_qasim_al_zahrawi" => 20,
            _ => 0,
        }
    }
}

pub(crate) fn install(r: &mut Ruleset, ids: StockIds) {
    use crate::{Channel::*, Domain, ModifierOp::*, TargetKind::*};
    use Legacy::*;
    use Predicate::*;
    let add = |target, channel, predicate, op| ModifierDef {
        target,
        channel,
        predicate,
        op,
    };
    r.global_modifiers.extend([
        add(
            City,
            SpaceProductionPercent,
            Retired(SpaceProduction),
            AddPercent(100),
        ),
        add(
            City,
            WorkTourismPercent,
            All(vec![
                Retired(ArtifactTourism),
                Work(crate::WorkKind::Artifact),
            ]),
            AddPercent(300),
        ),
        add(
            Unit,
            Healing,
            All(vec![Retired(LandHealing), UnitDomain(Domain::Land)]),
            Add(5),
        ),
    ]);
    for (building, legacy, amount) in [
        (ids.library, Libraries, 1),
        (ids.university, Universities, 2),
        (ids.research_lab, Laboratories, 4),
    ] {
        for b in r
            .buildings
            .iter_mut()
            .filter(|b| b.kind == building || b.replaces == Some(building))
        {
            b.modifiers.push(add(
                City,
                YieldFlat,
                Retired(legacy),
                AddYields(c6_core::Yields {
                    science: amount * 100,
                    ..c6_core::Yields::ZERO
                }),
            ));
        }
    }
}
