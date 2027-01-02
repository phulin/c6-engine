//! A preview may supply a hypothetical building or unit. Select the
//! declarations that participate in each preview while compiling the catalog.
use super::*;
use std::collections::BTreeMap;

fn trait_owner(s: ModifierSource) -> String {
    match s {
        ModifierSource::Leader(k) => format!("p.leader==Some(c6_rules::Leader::{k:?})"),
        ModifierSource::Civilization(k) => format!(
            "self.state.rules().leader(p.leader).is_some_and(|l|l.civilization==c6_rules::Civilization::{k:?})"
        ),
        _ => unreachable!(),
    }
}

pub(super) fn emit(out: &mut String, rows: &[&CompiledModifier]) {
    use ModifierSource::*;
    use Predicate::*;
    let mut local = String::new();
    let mut building = BTreeMap::<String, String>::new();
    let mut preview = String::new();
    let mut movement = String::new();
    let mut power_traits = String::new();
    for m in rows {
        if let ModifierOp::PoweredBuildingBonus(n) = m.def.op {
            writeln!(power_traits, "if {}{{extra+={n};}}", trait_owner(m.source)).unwrap();
        }
    }
    for &m in rows {
        let d = &m.def;
        if d.target == TargetKind::Unit
            && d.channel == Channel::MovementAllowance
            && matches!(m.source, Leader(_) | Civilization(_))
            && matches!(
                d.predicate,
                RecentLiberationWar | RecentTerritorialWar | RecentSurpriseWar
            )
            && let ModifierOp::Add(n) = d.op
        {
            writeln!(
                movement,
                "if {} && ({}){{total+={n};}}",
                trait_owner(m.source),
                requirements(m)
            )
            .unwrap();
        }
        let ModifierOp::AddYields(y) = d.op else {
            continue;
        };
        if d.target != TargetKind::City {
            continue;
        }
        if d.channel == Channel::BuildingYieldChange
            && let HasBuilding(k) = d.predicate
        {
            let apply = match m.source {
                Belief(..) => format!(
                    "if city.erased_follower_yields.is_none() && self.attached_source({},TargetKind::City){{total+={y:?};}}",
                    source(m.source)
                ),
                Policy(card) => format!(
                    "let card=c6_core::PolicyKind::{card:?};if p.has_policy_effects(card){{total+={y:?};}}if city.erased_building_cards.contains(card.index()){{total-={y:?};}}"
                ),
                Civilization(_) | Leader(_) => format!(
                    "if city.ownership_generation==0 && {}{{total+={y:?};}}",
                    trait_owner(m.source)
                ),
                _ => continue,
            };
            writeln!(local,"if b.kind==c6_core::BuildingKind::{k:?} || b.replaces==Some(c6_core::BuildingKind::{k:?}){{{apply}}}").unwrap();
        }
        if d.channel != Channel::YieldFlat {
            continue;
        }
        if let Building(k) = m.source {
            let part = building
                .entry(format!("c6_core::BuildingKind::{k:?}"))
                .or_default();
            if d.predicate == CityPowered {
                // ApplyYieldModifiers multiplies the civilization's powered
                // yield change along with the building's own yield.
                writeln!(part, "powered+={y:?};if let Some(p)=self.player{{let mut extra=0;{power_traits}powered+={};}}",reads::powered_change(y)).unwrap();
            } else {
                writeln!(
                    part,
                    "if {}{{ordinary+={y:?};}}",
                    conditions::condition(&d.predicate)
                )
                .unwrap();
            }
            continue;
        }
        let owner = match m.source {
            Policy(card) => format!("p.has_policy_effects(c6_core::PolicyKind::{card:?})"),
            Civilization(_) | Leader(_) => trait_owner(m.source),
            _ => continue,
        };
        let terms = match &d.predicate {
            Any(terms) => terms.as_slice(),
            p => std::slice::from_ref(p),
        };
        let sites = terms
            .iter()
            .filter_map(|p| match p {
                HasBuilding(k) => Some(format!(
                    "self.state.mapped_building(p.id,c6_core::BuildingKind::{k:?})==kind"
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        if !sites.is_empty() {
            writeln!(
                preview,
                "if {owner} && ({}){{total+={y:?};}}",
                sites.join(" || ")
            )
            .unwrap();
        }
    }
    writeln!(out,"
        pub(crate) fn initial_movement_bonus(&self)->i32{{
            let Some(p)=self.player else{{return 0}};let mut total=0;{movement} total
        }}
        pub(crate) fn local_building_changes(&self,city:&crate::state::City,b:&c6_rules::BuildingDef)->Yields{{
            let mut total=Yields::ZERO;let Some(p)=self.player else{{return total}};{local}total
        }}
        pub(crate) fn prospective_yields(&self,kind:c6_core::BuildingKind)->Yields{{
            let mut total=Yields::ZERO;let Some(p)=self.player else{{return total}};{preview}total
        }}
        pub(crate) fn building_components(&self,kind:c6_core::BuildingKind)->(Yields,Yields){{
            let mut ordinary=Yields::ZERO;let mut powered=Yields::ZERO;match kind{{").unwrap();
    for (kind, expr) in building {
        writeln!(out, "{kind}=>{{{expr}}}").unwrap();
    }
    out.push_str("_=>{}}(ordinary,powered)}\n");
}
