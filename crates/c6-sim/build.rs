//! Emit Rust from the complete catalog. Only source updates and itemized
//! queries use declaration keys. Ordinary reads use target-local bit masks.
use c6_rules::{Channel, CompiledModifier, ModifierOp, ModifierSource, Predicate, TargetKind};
use std::{collections::HashMap, env, fmt::Write, fs, path::PathBuf};

#[path = "build/amounts.rs"]
mod amounts;
#[path = "src/modifiers/channels.rs"]
mod channels;
#[path = "build/conditions.rs"]
mod conditions;
#[path = "build/grants.rs"]
mod grants;
#[path = "build/install.rs"]
mod install;
#[path = "build/previews.rs"]
mod previews;
#[path = "build/reads.rs"]
mod reads;
use channels::district_bonus;

#[derive(Default)]
struct Layout {
    scalars: Vec<Channel>,
    yields: Vec<Channel>,
    rows: Vec<Channel>,
    bits: usize,
}
fn slot(list: &mut Vec<Channel>, channel: Channel) -> usize {
    if let Some(i) = list.iter().position(|&c| c == channel) {
        return i;
    }
    list.push(channel);
    list.len() - 1
}

fn slots(list: &[Channel]) -> [u8; Channel::COUNT] {
    let mut result = [u8::MAX; Channel::COUNT];
    for (i, &c) in list.iter().enumerate() {
        result[c as usize] = u8::try_from(i).unwrap();
    }
    result
}

fn source(s: ModifierSource) -> String {
    use ModifierSource::*;
    let name = match s {
        Global => "Global".into(),
        Leader(k) => format!("Leader(c6_rules::Leader::{k:?})"),
        Civilization(k) => format!("Civilization(c6_rules::Civilization::{k:?})"),
        Policy(k) => format!("Policy(c6_core::PolicyKind::{k:?})"),
        Belief(k, b) => format!("Belief(c6_core::BeliefId::{k:?},c6_rules::BeliefKind::{b:?})"),
        Government(k) => format!("Government(c6_core::GovernmentKind::{k:?})"),
        Building(k) => format!("Building(c6_core::BuildingKind::{k:?})"),
        EmpireBuilding(k) => format!("EmpireBuilding(c6_core::BuildingKind::{k:?})"),
        District(k) => format!("District(c6_core::DistrictKind::{k:?})"),
        Wonder(k) => format!("Wonder(c6_core::WonderKind::{k:?})"),
        Promotion(k) => format!("Promotion(c6_core::PromotionKind::{k:?})"),
        Unit(k) => format!("Unit(c6_core::UnitKind::{k:?})"),
    };
    format!("ModifierSource::{name}")
}

fn key(m: &CompiledModifier) -> String {
    format!("({}, {})", source(m.source), m.ordinal)
}
fn requirements(m: &CompiledModifier) -> String {
    let d = &m.def;
    let mut check = conditions::condition(&d.predicate);
    if matches!(
        m.source,
        ModifierSource::Wonder(c6_core::WonderKind::StBasilsCathedral | c6_core::WonderKind::Petra)
    ) && d.target == TargetKind::Plot
    {
        let source = source(m.source);
        check = format!(
            "({check} || self.plot.is_some_and(|p|self.state.board().is_submerged(p) && self.state.board().pre_flood_effects.contains(&(p,{source}))))"
        );
    } else if matches!(
        m.source,
        ModifierSource::Building(_)
            | ModifierSource::Wonder(c6_core::WonderKind::HalicarnassusMausoleum)
    ) {
        let source = source(m.source);
        let plot = match d.target {
            TargetKind::Plot => Some("self.plot.filter(|&p|self.state.board().is_submerged(p))"),
            TargetKind::City if d.predicate == Predicate::OnOrAdjacentToCoast => {
                Some("self.city.map(|c|c.plot)")
            }
            _ => None,
        };
        if let Some(p) = plot {
            check = format!(
                "{p}.is_none_or(|p|!self.state.board().pre_flood_effects.contains(&(p,{source}))) && {check}"
            );
        }
    }
    if let ModifierSource::Building(k) = m.source {
        if d.channel == Channel::CityPower
            && d.predicate
                == Predicate::EstablishedPromotion(c6_rules::GovernorPromotion::RenewableEnergy)
        {
            check = format!(
                "self.city.is_none_or(|c|!c.pending_renewables.contains(&crate::state::governors::RenewableSource::Building(c6_core::BuildingKind::{k:?}))) && {check}"
            );
        }
    }
    if matches!(d.channel, Channel::Amenities | Channel::GrowthPercent)
        && let Some((_, minor)) = district_bonus(m)
    {
        check = format!(
            "(if self.retains_bonus(c6_rules::CityState::{minor:?}) {{self.receives_city_state_bonus(c6_rules::CityState::{minor:?})}} else {{{check}}})"
        );
    }
    if let Predicate::SpecialtyDistricts(n) = d.predicate {
        check = format!(
            "(self.retains_specialty({}, {n}) || {check})",
            source(m.source)
        );
    }
    if d.channel == Channel::BuildingYieldPercent
        && let ModifierSource::Policy(card) = m.source
    {
        check = check.replace(
            "self.adjacency_at_least(",
            &format!("self.for_card(c6_core::PolicyKind::{card:?}).adjacency_at_least("),
        );
    }
    check
}

fn main() {
    for f in ["build.rs", "src/modifiers/channels.rs", "build"] {
        println!("cargo:rerun-if-changed={f}");
    }
    let rules = c6_rules::Content {
        monopolies: true,
        ..c6_rules::Content::INSTALLED
    }
    .compiled();
    let mut seen = HashMap::new();
    let rows: Vec<_> = rules
        .modifiers
        .entries()
        .iter()
        .filter(|m| {
            // Leaders can share the same civilization ability.
            if let Some(def) = seen.insert((m.source, m.ordinal), &m.def) {
                assert_eq!(def, &m.def);
                false
            } else {
                true
            }
        })
        .collect();
    let mut layouts: [Layout; TargetKind::COUNT] = std::array::from_fn(|_| Layout::default());
    // Training and formation changes also write directly to these slots.
    use Channel::*;
    layouts[TargetKind::Unit as usize].scalars.extend([
        MovementAllowance,
        ExperiencePercent,
        Healing,
        FormationStrength,
        BombardFormationStrength,
        AntiAirStrength,
    ]);
    layouts[TargetKind::Combat as usize]
        .scalars
        .push(CombatStrength);
    let mut population_tiers = std::collections::BTreeSet::new();
    let mut file = String::new();
    let mut raw = String::new();
    let mut special = String::new();
    let mut install = String::new();
    let editable: std::collections::HashSet<_> = rules
        .modifiers
        .editable()
        .map(|m| (m.source, m.ordinal))
        .collect();
    let mut initial: [install::Initial; TargetKind::COUNT] =
        std::array::from_fn(|_| Default::default());
    let mut abilities = install::Initial::default();
    let mut lookup = String::new();
    let mut slots_used = [0usize; TargetKind::COUNT];
    // Flags are present on all three actor tables. Share their low bits.
    let flag_slots = rows
        .iter()
        .filter(|m| {
            matches!(m.def.op, ModifierOp::SetFlag(_)) && editable.contains(&(m.source, m.ordinal))
        })
        .count();
    for k in [TargetKind::Player, TargetKind::City, TargetKind::Unit] {
        slots_used[k as usize] = flag_slots;
    }
    let mut flags_used = 0;
    let mut loyalty = String::new();
    let mut flags = String::new();
    let mut flag_bits = 0;
    let mut live_flags = [0u64; c6_rules::RuleFlag::COUNT];
    let mut dynamic = Vec::new();
    // Keep each channel contiguous without changing order within a channel.
    let mut by_channel = rows.clone();
    by_channel.sort_by_key(|m| (m.def.target as usize, m.def.channel as usize));
    for m in by_channel {
        let key = key(m);
        let d = &m.def;
        let t = &mut layouts[d.target as usize];
        let ch = d.channel;
        if ch == BuildingYieldPercent
            && let Predicate::All(terms) = &d.predicate
        {
            for term in terms {
                if let Predicate::PopulationAtLeast(n) = term {
                    population_tiers.insert(*n);
                }
            }
        }
        let live = live_row(m);
        let condition = conditions::condition(&d.predicate);
        let require = requirements(m);
        if condition != "true" {
            writeln!(raw, "{key} => {condition},").unwrap();
        }
        if condition != require {
            writeln!(special, "{key} => {require},").unwrap();
        }
        if matches!(d.op, ModifierOp::Grant(_)) {
            continue;
        }
        let mut gate = conditions::gate(m);
        if gate != "true" && d.target == TargetKind::City {
            gate = format!("(self.city.is_none() || ({gate}))");
        }
        if !live && require != "true" {
            gate = if gate == "true" {
                require.clone()
            } else {
                format!("{gate} && ({require})")
            };
        }
        let action = match d.op {
            ModifierOp::SetFlag(f) if live => {
                let bit = flag_bits;
                flag_bits += 1;
                live_flags[f as usize] |= 1 << bit;
                writeln!(flags,"if flag==RuleFlag::{f:?} && t.ability_bits.contains({bit}) && ({require}) {{return true;}}").unwrap();
                format!(
                    "if add {{t.ability_bits.insert({bit});}}else{{t.ability_bits.remove({bit});}}"
                )
            }
            ModifierOp::SetFlag(f) => format!("t.adjust_flag(RuleFlag::{f:?},add);"),
            _ if ch == ExperiencePercent => format!("t.experience({},add);", amount(m).unwrap()),
            _ if !live && amount(m).is_some() => {
                let i = slot(&mut t.scalars, ch);
                if let (Predicate::CityLoyalty { min, max }, ModifierOp::AddPercent(n)) =
                    (&d.predicate, &d.op)
                {
                    writeln!(loyalty, "change({i},{min}..={max},{n});").unwrap();
                }
                format!("t.adjust({i},{},add);", amount(m).unwrap())
            }
            ModifierOp::AddYields(y) if !live => {
                format!("t.income({},{y:?},add);", slot(&mut t.yields, ch))
            }
            ModifierOp::HandicapYields { origin, step } if !live => format!(
                "t.income({}, self.handicap_yields({},{step:?}),add);",
                slot(&mut t.yields, ch),
                origin as i32
            ),
            _ => {
                let i = slot(&mut t.rows, ch);
                let bit = t.bits;
                t.bits += 1;
                dynamic.push((m, bit));
                format!("t.change_row({i},{bit},add);")
            }
        };
        let (group, next) = if matches!(d.op, ModifierOp::SetFlag(_)) {
            (&mut abilities, &mut flags_used)
        } else {
            (
                &mut initial[d.target as usize],
                &mut slots_used[d.target as usize],
            )
        };
        let slot = editable.contains(&(m.source, m.ordinal)).then(|| {
            let i = *next;
            *next += 1;
            writeln!(lookup, "{key}=>{i},").unwrap();
            i
        });
        group.push(m, &gate, &action, slot);
        if let Some(i) = slot {
            writeln!(
                install,
                "{key}=>{{if let Some(add)=t.membership({i},add,|| {gate}){{{action}}}}},"
            )
            .unwrap();
        } else if matches!(
            m.source,
            ModifierSource::Policy(_)
                | ModifierSource::Government(_)
                | ModifierSource::Promotion(_)
        ) {
            writeln!(install, "{key}=>{{if {gate} {{{action}}}}},").unwrap();
        }
    }
    writeln!(file,"const EDIT_SLOTS:[usize;TargetKind::COUNT]={slots_used:?};
        fn edit_slot(m:&CompiledModifier)->usize{{match (m.source,m.ordinal){{ {lookup} _=>unreachable!() }} }}
        #[allow(unused_parens)] impl Evaluation<'_> {{").unwrap();
    for target in [
        TargetKind::Player,
        TargetKind::Plot,
        TargetKind::City,
        TargetKind::Unit,
        TargetKind::Combat,
    ] {
        initial[target as usize].emit(&mut file, &format!("{target:?}").to_lowercase());
    }
    abilities.emit(&mut file, "abilities");
    file.push_str("}\n");
    assert!(flag_bits <= 64);
    grants::emit(&mut file, rules);
    reads::emit(&mut file, &rows, &dynamic, &layouts);
    writeln!(file,"
 #[allow(unused_parens)] impl Evaluation<'_> {{
 pub fn condition(&self,source:ModifierSource,ordinal:usize)->bool{{ match (source,ordinal){{ {raw} _=>true }} }}
 pub(super) fn requirements(&self,m:&CompiledModifier)->bool{{match (m.source,m.ordinal){{ {special} _=>self.compiled_condition(m) }} }}
 fn install(&self,t:&mut Table,m:&'static CompiledModifier,add:bool){{match (m.source,m.ordinal){{ {install} _=>unreachable!() }} }}
 pub(super) fn live_flag(&self,t:&Table,flag:RuleFlag)->bool{{ {flags} false }}
 }}
 impl Table {{
     #[inline(always)]
     pub(super) fn has_live_flag(&self, flag:RuleFlag)->bool{{
         const MASKS: [u64;RuleFlag::COUNT] = {live_flags:?};
         self.ability_bits.0 & MASKS[flag as usize] != 0
     }}
 }}
 fn loyalty_bands(mut change:impl FnMut(usize,std::ops::RangeInclusive<i16>,i32)){{ {loyalty} }}
 ").unwrap();
    writeln!(file, "static LAYOUTS: [Layout; TargetKind::COUNT] = [").unwrap();
    for t in &layouts {
        assert!(t.rows.len() <= u64::BITS as usize);
        writeln!(file,"Layout {{ scalar: {:?}, income: {:?}, rows: {:?}, amounts: {}, yields: {}, bits: {}, channels: {} }},",
            slots(&t.scalars), slots(&t.yields), slots(&t.rows),t.scalars.len(),t.yields.len(),t.bits,t.rows.len()).unwrap();
    }
    writeln!(file, "];").unwrap();
    // Rationalism and its counterparts only affect the district contribution
    // when a population change crosses one of the catalog thresholds.
    writeln!(
        file,
        "pub(crate) fn building_tier_changed(old: u16, new: u16) -> bool {{"
    )
    .unwrap();
    for n in population_tiers {
        writeln!(file, "if (old >= {n}) != (new >= {n}) {{ return true; }}").unwrap();
    }
    writeln!(file, "false }}").unwrap();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("effects.rs"),
        file,
    )
    .unwrap();
}

fn settled(p: &Predicate) -> bool {
    use Predicate::*;
    match p {
        Always
        | MajorHandicap { .. }
        | HasTech(_)
        | HasCivic(_)
        | Retired(_)
        | Age(_)
        | GoldenDedication(_)
        | PlayerEraAtLeast(_)
        | HasBuilding(_)
        | HasExactBuilding(_)
        | HasDistrict(_)
        | SuzerainOf(_)
        | ReceivesCityStateBonus(_)
        | SpecialtyDistricts(_)
        | HasWorldWonder
        | CityOnCoast
        | EstablishedGovernor(_)
        | EstablishedTitles(_)
        | CityStatePlayer
        | Builder
        | Settler
        | CombatUnit
        | AbilityTags(_)
        | CavalryAbilityClass
        | PromotionClass(_)
        | ReligiousUnit
        | SpreadsReligion
        | Formation(_)
        | UnitType(_)
        | UnitClass(_)
        | UnitDomain(_) => true,
        EstablishedPromotion(title) => *title != c6_rules::GovernorPromotion::LocalInformants,
        All(ps) | Any(ps) => ps.iter().all(settled),
        Not(p) => settled(p),
        _ => false,
    }
}

fn live_row(m: &CompiledModifier) -> bool {
    let channel = m.def.channel;
    // A retained specialty requirement overrides the count until
    // the policy is detached. Nested count checks use current districts.
    let loyalty_band = matches!(
        channel,
        Channel::YieldPercent | Channel::LoyaltyGrowthPercent
    ) && matches!(m.def.predicate, Predicate::CityLoyalty { .. });
    matches!(m.def.predicate, Predicate::SpecialtyDistricts(_))
        || (!loyalty_band && !settled(&m.def.predicate))
        || channel == Channel::BuildingYieldPercent
        || (m.def.target == TargetKind::City && itemized(channel))
        || district_bonus(m).is_some()
}

fn amount(m: &CompiledModifier) -> Option<String> {
    Some(match m.def.op {
        ModifierOp::Add(n) if m.def.channel == Channel::StockpileCapacity => {
            format!("self.state.game_speed().adjust({n})")
        }
        ModifierOp::Add(n) | ModifierOp::AddPercent(n) => n.to_string(),
        ModifierOp::HandicapScale { base, origin, step } => {
            format!("self.handicap({base},{},{step})", origin as i32)
        }
        _ => return None,
    })
}

// City tables track building, wonder and governor changes. An Industry
// can be placed, pillaged or replaced without changing any of those sources.
fn fixed_source(m: &CompiledModifier) -> bool {
    matches!(
        m.def.channel,
        Channel::GreatPersonFlat | Channel::SpaceProductionPercent
    ) && !matches!(m.def.predicate, Predicate::CityIndustry(_))
}

// These channels need individual sources for attribution, per-effect
// rounding, or predicates about the item being priced.
fn itemized(channel: Channel) -> bool {
    use Channel::*;
    matches!(
        channel,
        TourismFlat
            | GrowthPercent
            | GreatPersonFlat
            | CityPower
            | UnitProductionPercent
            | CityUnitProductionPercent
            | CityDistrictProductionPercent
            | BuildingProductionPercent
            | NonWonderProductionPercent
            | RiverCrossingBuildingProductionPercent
            | RiverCrossingDistrictProductionPercent
            | DistrictProductionPercent
            | WonderProductionPercent
            | ProjectProductionPercent
            | SpaceProductionPercent
    )
}
