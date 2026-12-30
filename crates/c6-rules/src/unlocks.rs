//! Reverse prerequisite lists. Preserve catalog order within every group,
//! including when one technology unlocks both ways to improve a resource.
use crate::Ruleset;
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, ProjectKind, ResourceKind, TechKind, UnitKind,
    WonderKind,
};

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ResearchUnlocks {
    pub units: Vec<UnitKind>,
    pub buildings: Vec<BuildingKind>,
    pub wonders: Vec<WonderKind>,
    pub districts: Vec<DistrictKind>,
    pub projects: Vec<ProjectKind>,
    /// Resources unlocked by generic land or water improvements.
    pub resources: Vec<ResourceKind>,
}

#[derive(Clone, Debug)]
pub struct UnlockIndex {
    techs: Vec<ResearchUnlocks>,
    civics: Vec<ResearchUnlocks>,
}

impl UnlockIndex {
    pub fn tech(&self, kind: TechKind) -> &ResearchUnlocks {
        &self.techs[kind.index()]
    }
    pub fn civic(&self, kind: CivicKind) -> &ResearchUnlocks {
        &self.civics[kind.index()]
    }
    pub(crate) fn compile(r: &Ruleset) -> Self {
        let mut index = Self {
            techs: vec![ResearchUnlocks::default(); r.techs.len()],
            civics: vec![ResearchUnlocks::default(); r.civics.len()],
        };
        macro_rules! catalog {
            ($field:ident, $rows:expr) => {
                for d in $rows {
                    index.insert(d.prereq_tech, d.prereq_civic, |row| row.$field.push(d.kind));
                }
            };
        }
        catalog!(units, r.units.iter());
        catalog!(buildings, r.available_buildings());
        catalog!(wonders, r.wonders.iter());
        catalog!(districts, r.available_districts());
        catalog!(projects, r.available_projects());
        for resource in &r.resources {
            for improvement in [Some(resource.improvement), resource.water_improvement]
                .into_iter()
                .flatten()
            {
                let Some(d) = r.improvements.get(improvement.index()) else {
                    continue;
                };
                if d.civilization.is_none() && d.city_state.is_none() {
                    index.insert(d.prereq_tech, d.prereq_civic, |row| {
                        if row.resources.last() != Some(&resource.kind) {
                            row.resources.push(resource.kind);
                        }
                    });
                }
            }
        }
        index
    }

    fn insert(
        &mut self,
        tech: Option<TechKind>,
        civic: Option<CivicKind>,
        add: impl Fn(&mut ResearchUnlocks),
    ) {
        if let Some(row) = tech.and_then(|t| self.techs.get_mut(t.index())) {
            add(row)
        }
        if let Some(row) = civic.and_then(|c| self.civics.get_mut(c.index())) {
            add(row)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scan(
        r: &Ruleset,
        matches: impl Fn(Option<TechKind>, Option<CivicKind>) -> bool,
    ) -> ResearchUnlocks {
        macro_rules! ids {
            ($field:ident, $rows:expr) => {
                $rows
                    .filter(|d| matches(d.prereq_tech, d.prereq_civic))
                    .map(|d| d.kind)
                    .collect()
            };
        }
        ResearchUnlocks {
            units: ids!(units, r.units.iter()),
            buildings: ids!(buildings, r.available_buildings()),
            wonders: ids!(wonders, r.wonders.iter()),
            districts: ids!(districts, r.available_districts()),
            projects: ids!(projects, r.available_projects()),
            resources: r
                .resources
                .iter()
                .filter(|d| {
                    let eligible = |i: c6_core::ImprovementKind| {
                        r.improvements.get(i.index()).is_some_and(|d| {
                            d.civilization.is_none()
                                && d.city_state.is_none()
                                && matches(d.prereq_tech, d.prereq_civic)
                        })
                    };
                    eligible(d.improvement) || d.water_improvement.is_some_and(eligible)
                })
                .map(|d| d.kind)
                .collect(),
        }
    }
    #[test]
    fn unlock_order_matches_every_catalog_scan() {
        let (stock, _) = crate::stock_rules();
        let verify = |r: &crate::CompiledRules| {
            for t in &r.techs {
                assert_eq!(*r.unlocks.tech(t.kind), scan(r, |k, _| k == Some(t.kind)));
            }
            for c in &r.civics {
                assert_eq!(*r.unlocks.civic(c.kind), scan(r, |_, k| k == Some(c.kind)));
            }
        };
        verify(stock);
        let mut rules = stock.rules.clone();
        let t = rules.techs[0].kind;
        let c = rules.civics[0].kind;
        for d in &mut rules.improvements {
            d.prereq_tech = Some(t);
            d.prereq_civic = Some(c);
        }
        for d in &mut rules.resources {
            d.water_improvement = Some(d.improvement);
        }
        verify(&crate::CompiledRules::new(rules));
    }
}
