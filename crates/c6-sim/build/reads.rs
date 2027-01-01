//! Generate one straight-line calculation for each contextual target/channel.
//! Source order matters for saturation and for independently rounded grants.
use super::*;
use amounts::{income, scalar};

fn production(m: &CompiledModifier) -> Option<String> {
    if m.def.target != TargetKind::City
        || !(itemized(m.def.channel) || m.def.channel == Channel::RiversideProductionPercent)
    {
        return None;
    }
    let q8 = |pct: i32| (pct * 256).div_euclid(100);
    match m.def.op {
        ModifierOp::AddPercent(n) => Some(q8(n).to_string()),
        ModifierOp::PerTechCompletion(k, n) => Some(format!(
            "self.tech_completions(c6_core::TechKind::{k:?})*{}",
            q8(n)
        )),
        _ => None,
    }
}

fn era_bonus(predicate: &Predicate) -> bool {
    match predicate {
        Predicate::WonderEraAtMost(_) | Predicate::WonderEraBetween(..) => true,
        Predicate::All(rows) => rows.iter().any(era_bonus),
        _ => false,
    }
}

// A proposed unit or a foreign host can have no installed table. The caller
// supplies only the sources belonging to that projection, in catalog order.
fn projections(out: &mut String, rows: &[&CompiledModifier]) {
    let mut amounts = String::new();
    let mut yields = String::new();
    let mut ticks = String::new();
    let mut powered = String::new();
    for &m in rows {
        let key = key(m);
        if let Some(code) = scalar(m) {
            writeln!(amounts, "{key}=>{{{code}}}").unwrap();
        }
        if let Some(code) = income(m) {
            writeln!(yields, "{key}=>{{{code}}}").unwrap();
        }
        if let Some(code) = production(m) {
            writeln!(ticks, "{key}=>({code},{}),", era_bonus(&m.def.predicate)).unwrap();
        }
        if let ModifierSource::Building(k) = m.source
            && m.def.predicate == Predicate::CityPowered
            && let ModifierOp::AddYields(y) = m.def.op
        {
            let boost = |v| if v > 0 { "extra" } else { "0" };
            writeln!(powered,"if c.has_operating_building(c6_core::BuildingKind::{k:?}){{total+=Yields::whole({},{},{},{},{},{});}}",boost(y.food),boost(y.production),boost(y.gold),boost(y.science),boost(y.culture),boost(y.faith)).unwrap();
        }
    }
    writeln!(out,"
    fn powered_bonus(&self,extra:i32)->Yields{{
        let mut total=Yields::ZERO;
        if let Some(c)=self.city{{{powered}}}
        total
    }}
    pub(super) fn apply_amount(&self,m:&CompiledModifier,mut total:i32)->i32{{
        match (m.source,m.ordinal){{{amounts} _=>{{}}}}
        total
    }}
    fn projected_q8(&self,m:&CompiledModifier)->(i32,bool){{
        match (m.source,m.ordinal){{{ticks} _=>(0,false)}}
    }}
    pub(crate) fn sum_entries<'r>(&self,entries:impl Iterator<Item=&'r CompiledModifier>,observed:Option<(LocalResources,u8)>)->Yields{{
        let mut total=Yields::ZERO;
        let mut religion=conversions::ReligionCounts::default();
        let mut deposits=observed.map(|d|d.0);
        for m in entries{{match (m.source,m.ordinal){{{yields} _=>{{}}}}}}
        total
    }}").unwrap();
}

fn emit_movement(out: &mut String, m: &CompiledModifier, bit: usize) {
    fn varies(p: &Predicate) -> bool {
        use Predicate::*;
        match p {
            UnitOnVegetation { .. } | FriendlyTerritory | EnemyTerritory | AtWarWithPlotOwner => {
                true
            }
            All(list) | Any(list) => list.iter().any(varies),
            Not(inner) => varies(inner),
            _ => false,
        }
    }
    let ModifierOp::Add(n) = m.def.op else {
        panic!("unexpected movement effect")
    };
    let check = conditions::condition(&m.def.predicate);
    if varies(&m.def.predicate) {
        let check = check.replace("self.", "site.");
        writeln!(
            out,
            "if t.active.contains({bit}){{ for (i,v) in total.iter_mut().enumerate(){{
            let site=Self{{movement:Some(MovementSite::ROWS[i]),..*self}};
            if {check}{{*v=v.saturating_add({n});}}
        }} }}"
        )
        .unwrap();
    } else {
        writeln!(out,"if t.active.contains({bit}) && ({check}){{ for v in &mut total{{*v=v.saturating_add({n});}} }}").unwrap();
    }
}

pub(super) fn emit(
    out: &mut String,
    rows: &[&CompiledModifier],
    dynamic: &[(&CompiledModifier, usize)],
    layouts: &[Layout],
) {
    use Channel::*;
    out.push_str("#[allow(unused_parens)] impl Evaluation<'_> {\n");
    projections(out, rows);
    let mut sums = String::new();
    let mut yields = String::new();
    let mut ticks = String::new();
    let mut movement = String::new();
    let mut sources = String::new();
    for (i, layout) in layouts.iter().enumerate() {
        for &channel in &layout.rows {
            let mut effects = dynamic
                .iter()
                .copied()
                .filter(|(m, _)| m.def.target as usize == i && m.def.channel == channel)
                .peekable();
            let target = effects.peek().unwrap().0.def.target;
            let name = format!("{target:?}_{channel:?}").to_lowercase();
            let pattern = format!("(TargetKind::{target:?},Channel::{channel:?})");
            let split = target == TargetKind::City && channel == YieldFlat;
            let mut sum = String::new();
            let mut income_body = String::new();
            let mut bonus = String::new();
            for (m, bit) in effects {
                let test = if target == TargetKind::City && fixed_sources(channel) {
                    "true".into()
                } else {
                    requirements(m)
                };
                let enabled = format!("t.active.contains({bit})");
                let guard = if test == "true" {
                    enabled.clone()
                } else {
                    format!("{enabled} && ({test})")
                };
                if target == TargetKind::City && (itemized(channel) || channel == FreeResource) {
                    writeln!(sources, "{}=>{guard},", key(m)).unwrap();
                }
                if target == TargetKind::Unit && channel == MovementAllowance {
                    emit_movement(&mut movement, m, bit);
                }
                if let Some(expr) = production(m) {
                    let dest = if era_bonus(&m.def.predicate) {
                        "era"
                    } else {
                        "total"
                    };
                    writeln!(bonus, "if {guard}{{{dest}+={expr};}}").unwrap();
                }
                if let Some(expr) = scalar(m) {
                    writeln!(sum, "if {guard}{{{expr}}}").unwrap();
                } else if let Some(expr) = income(m) {
                    if split && m.def.predicate == Predicate::CityPowered {
                        writeln!(
                            income_body,
                            "if {enabled}{{{}}}",
                            expr.replace("total+=", "powered+=")
                        )
                        .unwrap();
                    } else {
                        writeln!(income_body, "if {guard}{{{expr}}}").unwrap();
                    }
                } else {
                    assert!(matches!(
                        m.def.op,
                        ModifierOp::GreatPersonPoints(..) | ModifierOp::ResourceGrant(..)
                    ));
                }
            }
            if !sum.is_empty() {
                writeln!(
                    out,
                    "fn sum_{name}(&self,t:&Table,mut total:i32)->i32{{{sum} total}}"
                )
                .unwrap();
                writeln!(sums, "{pattern}=>self.sum_{name}(t,base),").unwrap();
            }
            if !income_body.is_empty() {
                let mut prelude = String::new();
                if income_body.contains("religion.scale_percent") {
                    prelude.push_str("let mut religion=conversions::ReligionCounts::default();");
                }
                if income_body.contains("deposits") {
                    prelude.push_str("let mut deposits=None;");
                }
                if income_body.contains("observed") {
                    prelude.push_str("let observed=None;");
                }
                if split {
                    writeln!(out,"pub(super) fn flat_components(&self,t:&Table)->(Yields,Yields){{
                        let mut powered=Yields::ZERO;let mut total=Yields::ZERO;{prelude}{income_body}(total,powered)
                    }}").unwrap();
                    writeln!(yields,"{pattern}=>{{let (ordinary,powered)=self.flat_components(t);if powered!=Yields::ZERO && self.city_powered().unwrap_or(false){{ordinary+powered}}else{{ordinary}}}},").unwrap();
                } else {
                    writeln!(out,"fn income_{name}(&self,t:&Table)->Yields{{let mut total=Yields::ZERO;{prelude}{income_body}total}}").unwrap();
                    writeln!(yields, "{pattern}=>self.income_{name}(t),").unwrap();
                }
            }
            if !bonus.is_empty() {
                let era = if bonus.contains("era+=") {
                    "let mut era=0;"
                } else {
                    "let era=0;"
                };
                writeln!(out,"fn ticks_{name}(&self,t:&Table)->(i32,i32){{let mut total=0;{era}{bonus}(total,era)}}").unwrap();
                writeln!(ticks, "Channel::{channel:?}=>self.ticks_{name}(t),").unwrap();
            }
        }
    }
    writeln!(out,"
    pub(super) fn installed_sum(&self,t:&Table,target:TargetKind,ch:Channel,base:i32)->i32{{match (target,ch){{{sums} _=>base}}}}
    pub(super) fn installed_income(&self,t:&Table,target:TargetKind,ch:Channel)->Yields{{match (target,ch){{{yields} _=>Yields::ZERO}}}}
    fn installed_source(&self,t:&Table,m:&CompiledModifier)->bool{{match(m.source,m.ordinal){{{sources} _=>false}}}}
    pub(crate) fn city_q8(&self,ch:Channel)->(i32,i32){{
        if let Some(t)=self.city_table(){{match ch{{{ticks} _=>(0,0)}}}}
        else{{let mut parts=(0,0);for m in self.matching(TargetKind::City,ch){{let (v,era)=self.projected_q8(m);if era{{parts.1+=v;}}else{{parts.0+=v;}}}} parts}}
    }}
    pub(super) fn movement_totals(&self,t:&Table,base:i32)->[i32;MovementSite::COUNT]{{
        let mut total=[base;MovementSite::COUNT];{movement}total
    }}
    }}").unwrap();
}
