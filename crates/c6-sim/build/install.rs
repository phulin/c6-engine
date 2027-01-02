//! Generate the initial writes grouped by their owner. An existing table
//! takes the individual edit path, with the same gates, slots and amounts.
use super::*;

#[derive(Default)]
pub(super) struct Initial {
    groups: Vec<(ModifierSource, TargetKind, String)>,
}

impl Initial {
    pub fn push(&mut self, m: &CompiledModifier, gate: &str, action: &str, slot: Option<usize>) {
        if matches!(m.source, ModifierSource::Promotion(_)) {
            return;
        }
        // A leader can grant flags with different targets. Only building
        // and belief attachment depend on the declared target.
        let target = match m.source {
            ModifierSource::Building(_) | ModifierSource::Belief(..) => m.def.target,
            _ => TargetKind::Player,
        };
        let group = self
            .groups
            .iter()
            .position(|(s, t, _)| *s == m.source && *t == target)
            .unwrap_or_else(|| {
                self.groups.push((m.source, target, String::new()));
                self.groups.len() - 1
            });
        let body = &mut self.groups[group].2;
        let write = slot.map_or(String::new(), |i| format!("t.installed.insert({i});"));
        // Optional modes append global rows to the base catalog.
        let optional = m.source == ModifierSource::Global
            && m.ordinal >= c6_rules::stock_rules().global_modifiers.len();
        if optional {
            write!(
                body,
                "if self.state.rules().global_modifiers.len()>{} {{",
                m.ordinal
            )
            .unwrap();
        }
        if gate == "true" {
            writeln!(body, "{write}{action}").unwrap();
        } else {
            writeln!(body, "if {gate} {{{write}{action}}}").unwrap();
        }
        if optional {
            body.push('}');
        }
    }

    pub fn emit(&self, out: &mut String, name: &str) {
        use ModifierSource::*;
        let mut globals = String::new();
        let mut unit = String::new();
        let mut government = String::new();
        let mut policy = String::new();
        let mut leader = String::new();
        let mut civ = String::new();
        let mut rest = String::new();
        let mut buildings = String::new();
        let mut pantheon = String::new();
        for (s, target, body) in &self.groups {
            match *s {
                Global => globals.push_str(body),
                Unit(k) => writeln!(unit, "c6_core::UnitKind::{k:?}=>{{{body}}}").unwrap(),
                Policy(k) => writeln!(policy, "c6_core::PolicyKind::{k:?}=>{{{body}}}").unwrap(),
                Government(k) => {
                    writeln!(government, "c6_core::GovernmentKind::{k:?}=>{{{body}}}").unwrap()
                }
                Leader(k) => writeln!(leader, "c6_rules::Leader::{k:?}=>{{{body}}}").unwrap(),
                Civilization(k) => {
                    writeln!(civ, "c6_rules::Civilization::{k:?}=>{{{body}}}").unwrap()
                }
                Belief(k, c6_rules::BeliefKind::Pantheon) => {
                    writeln!(pantheon, "Some(c6_core::BeliefId::{k:?})=>{{{body}}}").unwrap()
                }
                Building(k) if *target == TargetKind::City => {
                    writeln!(buildings, "c6_core::BuildingKind::{k:?}=>{{{body}}}").unwrap()
                }
                _ => {
                    let enabled = match s {
                        Building(k) | EmpireBuilding(k) => format!(
                            "self.state.rules().content.building_enabled(c6_core::BuildingKind::{k:?}) && "
                        ),
                        District(k) => format!(
                            "self.state.rules().content.district_enabled(c6_core::DistrictKind::{k:?}) && "
                        ),
                        _ => String::new(),
                    };
                    writeln!(
                        rest,
                        "if {enabled}self.attached_source({},TargetKind::{target:?}){{{body}}}",
                        source(*s)
                    )
                    .unwrap();
                }
            }
        }
        writeln!(
            out,
            "fn init_{name}(&self,t:&mut Table,p:&crate::state::Player){{let add=true;{globals}"
        )
        .unwrap();
        if !pantheon.is_empty() {
            writeln!(out, "match p.pantheon{{{pantheon}_=>{{}}}}").unwrap();
        }
        if !policy.is_empty() {
            writeln!(out,"for (i,&card) in p.active_policies.iter().enumerate(){{
                if p.active_policies[..i].contains(&card) || !p.has_policy_effects(card){{continue;}}
                match card{{{policy}_=>{{}}}}
            }}").unwrap();
        }
        if !government.is_empty() {
            writeln!(out, "match p.government{{{government}_=>{{}}}}").unwrap();
        }
        if !buildings.is_empty() {
            writeln!(out,"if let Some(c)=self.city{{
                for i in c.modifier_buildings(p).iter_ones(){{
                    let k=self.state.rules().buildings[i].kind;
                    if !c.pillaged_buildings.contains(i) && self.state.rules().content.building_enabled(k){{match k{{{buildings}_=>{{}}}}}}
                }}
            }}").unwrap();
        }
        out.push_str(&rest);
        // Each kind's template is a straight-line sequence of constant
        // writes, including activation bits for contextual combat effects.
        if !unit.is_empty() {
            writeln!(
                out,
                "if let Some(u)=self.unit{{match u.kind{{{unit}_=>{{}}}}}}"
            )
            .unwrap();
        }
        if !leader.is_empty() || !civ.is_empty() {
            writeln!(
                out,
                "if let Some(l)=self.state.rules().leader(p.leader){{
                match l.leader{{{leader}_=>{{}}}}
                match l.civilization{{{civ}_=>{{}}}}
            }}"
            )
            .unwrap();
        }
        out.push_str("}\n");
    }
}
