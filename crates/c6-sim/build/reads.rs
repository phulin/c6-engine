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
    let mut private = String::new();
    for &m in rows {
        let key = key(m);
        if let Some(code) = scalar(m) {
            writeln!(amounts, "{key}=>{{{code}}}").unwrap();
        }
        if m.def.channel == Channel::TradeSent
            && matches!(
                m.def.op,
                ModifierOp::TradeProgressDifference(_) | ModifierOp::PerDestinationImprovement(..)
            )
        {
            writeln!(private, "{key}=>true,").unwrap();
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
            writeln!(
                powered,
                "if c.has_operating_building(c6_core::BuildingKind::{k:?}){{total+={};}}",
                powered_change(y)
            )
            .unwrap();
        }
    }
    writeln!(out,"
    pub(crate) fn trade_terms(&self,observed:Option<(LocalResources,u8)>)->Yields{{
        let rows=self.catalog(TargetKind::City,Channel::TradeSent).filter(|m|{{
            let private=match (m.source,m.ordinal){{{private} _=>false}};
            private==observed.is_none() && self.active(m)
        }});
        self.sum_entries(rows,observed)
    }}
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

fn emit_movement(out: &mut String, m: &CompiledModifier, enabled: &str) {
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
            "if {enabled}{{ for (i,v) in total.iter_mut().enumerate(){{
            let site=Self{{movement:Some(MovementSite::ROWS[i]),..*self}};
            if {check}{{*v=v.saturating_add({n});}}
        }} }}"
        )
        .unwrap();
    } else {
        writeln!(
            out,
            "if {enabled} && ({check}){{ for v in &mut total{{*v=v.saturating_add({n});}} }}"
        )
        .unwrap();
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
    previews::emit(out, rows);
    let mut sums = String::new();
    let mut yields = String::new();
    let mut ticks = String::new();
    let mut movement = String::new();

    for (i, layout) in layouts.iter().enumerate() {
        for &channel in &layout.rows {
            let effects: Vec<_> = dynamic
                .iter()
                .copied()
                .filter(|(m, _)| m.def.target as usize == i && m.def.channel == channel)
                .collect();
            let target = effects[0].0.def.target;
            let name = format!("{target:?}_{channel:?}").to_lowercase();
            let pattern = format!("(TargetKind::{target:?},Channel::{channel:?})");
            let split = target == TargetKind::City && channel == YieldFlat;
            let mut installed = String::new();
            let mut projected = String::new();
            let mut sum = String::new();
            let mut income_body = String::new();
            let mut bonus = String::new();
            // One word load covers every guard in a block. Sparse channels
            // skip up to sixteen source checks at once.
            for block in effects.chunk_by(|a, b| a.1 / 16 == b.1 / 16) {
                let word = block[0].1 / 64;
                let mask = block
                    .iter()
                    .fold(0u64, |mask, (_, bit)| mask | 1 << (bit % 64));
                let start = [
                    installed.len(),
                    sum.len(),
                    income_body.len(),
                    bonus.len(),
                    movement.len(),
                ];
                for &(m, bit) in block {
                    let test = if target == TargetKind::City && fixed_source(m) {
                        "true".into()
                    } else {
                        requirements(m)
                    };
                    let enabled = format!("active & {}u64 != 0", 1u64 << (bit % 64));
                    let guard = if test == "true" {
                        enabled.clone()
                    } else {
                        format!("{enabled} && ({test})")
                    };
                    if let Some(call) = contribution(m) {
                        writeln!(installed, "if {guard}{{{call}}}").unwrap();
                        writeln!(projected, "{}=>{{{call}}}", key(m)).unwrap();
                    }
                    if target == TargetKind::Unit && channel == MovementAllowance {
                        emit_movement(&mut movement, m, &enabled);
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
                for (body, offset) in [
                    &mut installed,
                    &mut sum,
                    &mut income_body,
                    &mut bonus,
                    &mut movement,
                ]
                .into_iter()
                .zip(start)
                {
                    if body.len() == offset {
                        continue;
                    }
                    let mut header = format!("let active=t.active[{word}].0;");
                    if block.len() >= 4 {
                        write!(header, "if active & {mask}u64 != 0 {{").unwrap();
                        body.push('}');
                    }
                    body.insert_str(offset, &header);
                }
            }
            if !installed.is_empty() {
                contributions(out, target, channel, &installed, &projected);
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
    pub(crate) fn city_q8(&self,ch:Channel)->(i32,i32){{
        if let Some(t)=self.city_table(){{match ch{{{ticks} _=>(0,0)}}}}
        else{{let mut parts=(0,0);for m in self.matching(TargetKind::City,ch){{let (v,era)=self.projected_q8(m);if era{{parts.1+=v;}}else{{parts.0+=v;}}}} parts}}
    }}
    pub(super) fn movement_totals(&self,t:&Table,base:i32)->[i32;MovementSite::COUNT]{{
        let mut total=[base;MovementSite::COUNT];{movement}total
    }}
    }}").unwrap();
}

// These consumers need individual contributions, before aggregation. Use
// the same guards as the total and keep the exceptional arithmetic local.
fn contributions(
    out: &mut String,
    target: TargetKind,
    channel: Channel,
    body: &str,
    projected: &str,
) {
    use Channel::*;
    let signature = match channel {
        FreeResource if target == TargetKind::City => {
            "city_resources(&self,mut give:impl FnMut(c6_core::ResourceKind,i32))"
        }
        FreeResource => "player_resources(&self,mut give:impl FnMut(c6_core::ResourceKind,i32))",
        LuxuryImport => "luxuries(&self,mut give:impl FnMut(c6_core::ResourceKind,i32))",
        GreatPersonFlat => {
            "person_points(&self,mut give:impl FnMut(c6_rules::GreatPersonClass,i32,bool))"
        }
        CityPower => "power_sources(&self,mut give:impl FnMut(ModifierSource,i32))",
        TourismFlat => "tourism_sources(&self,mut give:impl FnMut(ModifierSource,i32))->i32",
        _ => unreachable!(),
    };
    let (init, end) = if channel == TourismFlat {
        ("let mut coastal=0;", "coastal")
    } else {
        ("", "")
    };
    writeln!(out,"pub(crate) fn {signature}{{
        {init}
        if let Some(t)=self.table(TargetKind::{target:?}){{{body}}}
        else{{for m in self.matching(TargetKind::{target:?},Channel::{channel:?}){{match (m.source,m.ordinal){{{projected} _=>unreachable!()}}}}}}
        {end}
    }}").unwrap();
}

fn contribution(m: &CompiledModifier) -> Option<String> {
    use ModifierOp::*;
    Some(match (m.def.channel, m.def.op) {
        (_, ResourceGrant(k, n)) => format!("give(c6_core::ResourceKind::{k:?},{n});"),
        (_, GreatPersonPoints(k, n)) => format!(
            "give(c6_rules::GreatPersonClass::{k:?},{n},{});",
            matches!(m.source, ModifierSource::Wonder(_))
        ),
        (Channel::CityPower | Channel::TourismFlat, Add(n)) => {
            format!("give({},{n});", source(m.source))
        }
        (Channel::TourismFlat, PerCoastalWonder(n)) => format!("coastal+={n};"),
        _ => return None,
    })
}

pub(super) fn powered_change(y: c6_core::Yields) -> String {
    let boost = |v| if v > 0 { "extra" } else { "0" };
    format!(
        "Yields::whole({},{},{},{},{},{})",
        boost(y.food),
        boost(y.production),
        boost(y.gold),
        boost(y.science),
        boost(y.culture),
        boost(y.faith)
    )
}
