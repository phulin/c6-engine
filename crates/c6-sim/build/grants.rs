//! One entry point per trigger. Generate the common grants first and then
//! the leader's own grants, preserving declaration order inside each group.
use super::*;
use c6_rules::{CombatTrigger, Grant, ModifierHook, RewardYield, UnitTrigger};

fn action(g: Grant) -> String {
    use Grant::*;
    match g {
        GoldenAgeTradeCapacity(n) | ForeignContinentTradeCapacity(n) => {
            format!("w.add_trade_capacity(owner,{n});")
        }
        ForeignContinentUnit(class) => format!(
            "construction::grant_best_unit(w,city,plot,|u|u.promotion_class==c6_rules::UnitClass::{class:?});"
        ),
        DistrictNavalUnit(k) => format!(
            "if kind==c6_core::DistrictKind::{k:?}{{construction::grant_best_unit(w,city,plot,|u|u.domain==c6_rules::Domain::Sea);}}"
        ),
        CaptureEureka => "crate::movement::villages::eurekas(w,owner,1);".into(),
        CaptureInspiration => "crate::movement::villages::inspirations(w,owner,1);".into(),
        CaptureHeal(n) => format!(
            "for id in w.state().players().get(owner).unwrap().units.clone(){{heal(w,id,{n});}}"
        ),
        StartTech(k) => {
            format!("w.grant_tech(owner,TechKind::{k:?});w.set_district_discounts(owner,None);")
        }
        StartBoost(k) => format!("progression::boost_tech(w,owner,TechKind::{k:?});"),
        DedicationBoost(d, e, k) => format!(
            "if dedication==c6_rules::Dedication::{d:?} && w.state().world_era()==c6_rules::Era::{e:?}{{progression::boost_tech(w,owner,TechKind::{k:?});}}"
        ),
        CapitalUnit(UnitTrigger::Dedication(d), k) => format!(
            "if dedication==c6_rules::Dedication::{d:?}{{capital_unit(w,owner,c6_core::UnitKind::{k:?});}}"
        ),
        CapitalUnit(UnitTrigger::Research(t), k) => {
            format!("if tech==TechKind::{t:?}{{capital_unit(w,owner,c6_core::UnitKind::{k:?});}}")
        }
        CapitalUnit(UnitTrigger::CapitalAssigned, k) => format!(
            "construction::grant_exact_in_city(w,city,c6_core::UnitKind::{k:?});"
        ),
        CapitalUnit(UnitTrigger::CapitalFounded, k) => format!(
            "if first{{construction::grant_exact_in_city(w,city,c6_core::UnitKind::{k:?});}}"
        ),
        CapitalPopulation(n) => format!(
            "if first{{progression::religion::benefits::change_population(w,city,w.cities().get(city).unwrap().population+{n});}}"
        ),
        FoundUnit(k) | AcquiredUnit(k) => {
            format!("construction::grant_in_city(w,city,c6_core::UnitKind::{k:?});")
        }
        CheapestBuilding => "cheapest_building(w,city);".into(),
        TradingPost(_) => "trade::establish_post(w,owner,city);".into(),
        CapitalRoad => "trade::connect_capital(w,owner,city);".into(),
        AnnexTradePlot(n) => format!("trade::annex(w,owner,plot,{n});"),
        FirstEraTechCulture {
            minimum,
            science_multiplier,
        } => format!(
            "first_era_culture(w,owner,tech,c6_rules::Era::{minimum:?},{science_multiplier});"
        ),
        Heal(CombatTrigger::Kill, n) => format!("heal(w,unit,{n});"),
        Heal(CombatTrigger::Camp, n) => format!("if let Some(id)=unit{{heal(w,id,{n});}}"),
        CampFaith(n) => format!(
            "let amount=if unit.is_some(){{w.state().game_speed().adjust({n})}}else{{{n}}};w.change_faith(owner,i64::from(amount)*100);"
        ),
        KillYield {
            yield_kind,
            percent,
            earlier_era_only,
        } => {
            let grant = match yield_kind {
                RewardYield::Gold => "w.change_gold(owner,i64::from(amount));",
                RewardYield::Culture => "progression::instant_culture(w,owner,amount);",
                RewardYield::Science => "progression::instant_science(w,owner,amount);",
                RewardYield::Faith => "w.change_faith(owner,i64::from(amount));",
            };
            // Truncate to whole yield before applying the game speed.
            let change = format!(
                "let amount=w.state().game_speed().adjust(strength*{percent}/100)*100;{grant}"
            );
            if earlier_era_only {
                format!("if earlier{{{change}}}")
            } else {
                change
            }
        }
    }
}

fn grant(out: &mut String, m: &CompiledModifier, context: &str) {
    let ModifierOp::Grant(g) = m.def.op else {
        unreachable!()
    };
    let change = action(g);
    let check = requirements(m).replace("self.", "ctx.");
    if check == "true"
        && matches!(
            m.source,
            ModifierSource::Leader(_) | ModifierSource::Civilization(_)
        )
    {
        writeln!(out, "{change}").unwrap();
        return;
    }
    writeln!(out,"{{let s=w.state();let ctx={context};if ctx.attached_source({}, TargetKind::{:?}) && ({check}){{{change}}}}}",source(m.source),m.def.target).unwrap();
}

pub(super) fn emit(out: &mut String, r: &c6_rules::CompiledRules) {
    use ModifierHook::*;
    let player = "Evaluation::for_player(s,owner)";
    let local = "Evaluation::for_city_as(s,owner,city)";
    let unit =
        "{let mut ctx=Evaluation::for_player(s,owner).with_unit(unit);ctx.plot=Some(plot);ctx}";
    out.push_str("#[allow(unused_parens)] pub mod grants {
    use super::*; use crate::{WorldMut,progression,economy::{construction,trade},traits::{capital_unit,cheapest_building,first_era_culture,heal}};
    use c6_core::TechKind;\n");
    let hooks = [
        GameStart,
        CityFounded,
        CapitalAssigned,
        CityAcquired,
        CityConquered,
        RouteStarted,
        TraderMoved,
        TechCompleted,
        UnitDefeated,
        DedicationSelected,
        CampCleared,
        NewContinentFounded,
        DistrictCompleted,
        GoldenAgeStarted,
    ];
    assert_eq!(hooks.len(), ModifierHook::COUNT);
    for hook in hooks {
        let (name, params, context) = match hook {
            GameStart => ("start", "", player),
            GoldenAgeStarted => ("golden_age", "", player),
            NewContinentFounded => ("foreign_settlement", "city:CityId,plot:PlotId", local),
            DistrictCompleted => (
                "district_completed",
                "city:CityId,kind:c6_core::DistrictKind,plot:PlotId",
                "{let mut ctx=Evaluation::for_city_as(s,owner,city);ctx.plot=Some(plot);ctx}",
            ),
            CityConquered => ("conquered", "city:CityId", local),
            CityAcquired => ("acquired", "city:CityId", local),
            CityFounded => ("found", "city:CityId,first:bool", local),
            CapitalAssigned => ("capital_assigned", "city:CityId", local),
            RouteStarted => (
                "route_started",
                "_origin:CityId,city:CityId",
                "{let mut ctx=Evaluation::for_city_as(s,owner,_origin);ctx.plot=s.cities().get(city).map(|c|c.plot);ctx}",
            ),
            TraderMoved => (
                "trader_moved",
                "_unit:UnitId,plot:PlotId",
                "{let mut ctx=Evaluation::for_player(s,owner).with_unit(_unit);ctx.plot=Some(plot);ctx}",
            ),
            TechCompleted => ("research", "tech:TechKind", player),
            DedicationSelected => ("dedicated", "dedication:c6_rules::Dedication", player),
            UnitDefeated => (
                "defeat",
                "unit:UnitId,strength:i32,earlier:bool,plot:PlotId",
                unit,
            ),
            CampCleared => (
                "camp",
                "plot:PlotId,unit:Option<UnitId>",
                "{let mut ctx=Evaluation::for_player(s,owner);if let Some(id)=unit{ctx=ctx.with_unit(id);}ctx.plot=Some(plot);ctx}",
            ),
        };
        let mut body = String::new();
        let n = r.modifiers.triggered(None, hook).count();
        for m in r.modifiers.triggered(None, hook) {
            grant(&mut body, m, context);
        }
        let mut leaders = String::new();
        for l in &r.leaders {
            let mut grants = String::new();
            for m in r.modifiers.triggered(Some(l.leader), hook).skip(n) {
                grant(&mut grants, m, context);
            }
            if !grants.is_empty() {
                writeln!(
                    leaders,
                    "Some(c6_rules::Leader::{:?})=>{{{grants}}}",
                    l.leader
                )
                .unwrap();
            }
        }
        writeln!(
            out,
            "pub fn {name}(w:&mut WorldMut<'_>,owner:PlayerId,{params}){{"
        )
        .unwrap();
        if leaders.is_empty() {
            writeln!(out, "{body}").unwrap();
        } else {
            writeln!(out,"let leader=w.rules().leader(w.state().players().get(owner).and_then(|p|p.leader)).map(|l|l.leader);{body} match leader{{{leaders} _=>{{}}}}").unwrap();
        }
        out.push_str("}\n");
    }
    out.push_str("}\n");
}
