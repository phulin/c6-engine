//! Reverse prerequisite lists. Preserve catalog order within every group,
//! including when one technology unlocks both ways to improve a resource.
use crate::{
    CompiledModifier, ModifierOp, Predicate, Ruleset, TargetKind, resources::YieldRequirement,
};
use c6_core::BitMask64;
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
    pub reveals: BitMask64,
    pub improvement_yields: BitMask64,
    pub adjacent_yields: BitMask64,
    pub player_modifiers: bool,
    pub city_modifiers: bool,
    pub plot_modifiers: bool,
    pub unit_modifiers: bool,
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
    pub(crate) fn compile(r: &Ruleset, modifiers: &[CompiledModifier]) -> Self {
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
        let mut units: Vec<_> = r.units.iter().collect();
        units.sort_unstable_by_key(|u| u.collection_index);
        catalog!(units, units);
        catalog!(buildings, r.available_buildings());
        catalog!(wonders, r.wonders.iter());
        catalog!(districts, r.available_districts());
        catalog!(projects, r.available_projects());
        for m in modifiers {
            index.research_predicates(&m.def.predicate, m);
        }
        // Château counts adjacent wonders directly in the plot yield calculation.
        index.insert(Some(TechKind::Flight), None, |row| {
            row.improvement_yields
                .insert(c6_core::ImprovementKind::Chateau.index());
        });
        for d in r.available_improvements() {
            for req in d
                .bonus_yields
                .iter()
                .map(|x| x.0)
                .chain(d.production_civic.map(YieldRequirement::Civic))
                .chain(d.housing_civic.map(YieldRequirement::Civic))
                .chain(d.housing_tech.map(YieldRequirement::Tech))
                .chain(
                    d.adjacency
                        .iter()
                        .flat_map(|a| [a.required_progress, a.obsolete])
                        .flatten(),
                )
            {
                let row = match req {
                    YieldRequirement::Civic(c) => index.civics.get_mut(c.index()),
                    YieldRequirement::Tech(t) => index.techs.get_mut(t.index()),
                };
                if let Some(row) = row {
                    row.improvement_yields.insert(d.kind.index());
                }
            }
            if let Some((c, t)) = d.nazca_unlocks {
                index.insert(Some(t), Some(c), |row| {
                    row.adjacent_yields.insert(d.kind.index());
                });
            }
        }
        for resource in &r.resources {
            index.insert(resource.reveal_tech, resource.reveal_civic, |row| {
                row.reveals.insert(resource.kind.index());
            });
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

    fn research_predicates(&mut self, p: &Predicate, m: &CompiledModifier) {
        let row = match p {
            Predicate::HasTech(t) => self.techs.get_mut(t.index()),
            Predicate::HasCivic(c) => self.civics.get_mut(c.index()),
            Predicate::All(ps) | Predicate::Any(ps) => {
                for p in ps {
                    self.research_predicates(p, m);
                }
                return;
            }
            Predicate::Not(p) => return self.research_predicates(p, m),
            _ => return,
        };
        let Some(row) = row else { return };
        // Ability flags are included in every subject's table.
        let flag = matches!(m.def.op, ModifierOp::SetFlag(_));
        row.player_modifiers |= flag || m.def.target == TargetKind::Player;
        row.city_modifiers |= flag || m.def.target == TargetKind::City;
        row.plot_modifiers |= m.def.target == TargetKind::Plot;
        row.unit_modifiers |= flag || matches!(m.def.target, TargetKind::Unit | TargetKind::Combat);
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
        let mut units = r.units.iter().collect::<Vec<_>>();
        units.sort_unstable_by_key(|u| u.collection_index);
        ResearchUnlocks {
            units: ids!(units, units.into_iter()),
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
            ..Default::default()
        }
    }
    #[test]
    fn unlock_order_matches_every_catalog_scan() {
        fn check(row: &ResearchUnlocks, expected: ResearchUnlocks) {
            assert_eq!(row.units, expected.units);
            assert_eq!(row.buildings, expected.buildings);
            assert_eq!(row.wonders, expected.wonders);
            assert_eq!(row.districts, expected.districts);
            assert_eq!(row.projects, expected.projects);
            assert_eq!(row.resources, expected.resources);
        }
        let stock = crate::stock_rules();
        let verify = |r: &crate::CompiledRules| {
            for t in &r.techs {
                check(r.unlocks.tech(t.kind), scan(r, |k, _| k == Some(t.kind)));
            }
            for c in &r.civics {
                check(r.unlocks.civic(c.kind), scan(r, |_, k| k == Some(c.kind)));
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
