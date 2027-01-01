//! Compile the recurring stock effects. An entity stores only the amounts
//! and row boundaries that its target can receive.
use c6_rules::{Channel, CompiledModifier, ModifierOp, Predicate, TargetKind};
use std::{env, fmt::Write, fs, path::PathBuf};

#[path = "src/modifiers/channels.rs"]
mod channels;
#[path = "build/conditions.rs"]
mod conditions;
use channels::{district_bonus, itemized};

#[derive(Default)]
struct Layout {
    scalars: Vec<Channel>,
    yields: Vec<Channel>,
    rows: Vec<Channel>,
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

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/modifiers/channels.rs");
    println!("cargo:rerun-if-changed=build/conditions.rs");
    let mut checks = conditions::Conditions::default();
    checks.index("true".into());
    let rules = c6_rules::stock_rules();
    let mut rows: Vec<_> = rules.modifiers.entries().iter().collect();
    rows.sort_unstable_by_key(|m| m.program);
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
    writeln!(file, "static PROGRAMS: [Program; {}] = [", rows.len()).unwrap();
    for (i, m) in rows.into_iter().enumerate() {
        assert_eq!(i, m.program as usize);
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
        let op = match d.op {
            ModifierOp::Grant(_) => "Write::Trigger".to_string(),
            ModifierOp::SetFlag(f) => format!("Write::Flag(RuleFlag::{f:?})"),
            _ if ch == ExperiencePercent => {
                assert_eq!(d.target, TargetKind::Unit);
                "Write::Experience".to_string()
            }
            _ if live => format!("Write::Row({})", slot(&mut t.rows, ch)),
            ModifierOp::Add(n) if ch == StockpileCapacity => {
                format!("Write::Capacity({}, {n})", slot(&mut t.scalars, ch))
            }
            ModifierOp::Add(n) | ModifierOp::AddPercent(n) => {
                format!("Write::Amount({}, {n})", slot(&mut t.scalars, ch))
            }
            ModifierOp::HandicapScale { .. } => {
                format!("Write::Handicap({})", slot(&mut t.scalars, ch))
            }
            ModifierOp::AddYields(_) | ModifierOp::HandicapYields { .. } => {
                format!("Write::Income({})", slot(&mut t.yields, ch))
            }
            _ => format!("Write::Row({})", slot(&mut t.rows, ch)),
        };
        let gate = checks.index(conditions::gate(m));
        let test = checks.index(conditions::condition(&d.predicate));
        writeln!(
            file,
            "Program {{ live: {live}, write: {op}, gate: {gate}, test: {test} }},"
        )
        .unwrap();
    }
    writeln!(file, "];\nstatic LAYOUTS: [Layout; TargetKind::COUNT] = [").unwrap();
    for t in &layouts {
        assert!(t.rows.len() <= u64::BITS as usize);
        writeln!(file,"Layout {{ scalar: {:?}, income: {:?}, rows: {:?}, amounts: {}, yields: {}, boundaries: {} }},",
            slots(&t.scalars), slots(&t.yields), slots(&t.rows),t.scalars.len(),t.yields.len(),t.rows.len()+1).unwrap();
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
    checks.emit(&mut file);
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
