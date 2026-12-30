//! A table belongs to a player, city or unit kind. It never captures a
//! particular fight, work, production order, promotion or trade partner.
use super::*;
use c6_rules::RuleFlag;
use std::sync::{Arc, OnceLock};

type Slot = OnceLock<Arc<Holder>>;
#[derive(Clone, Default)]
pub(crate) struct Effects {
    players: Vec<Slot>,
    cities: Vec<Slot>,
}

struct Holder {
    owner: PlayerId,
    values: [OnceLock<Table>; 2],
    kinds: OnceLock<Vec<Slot>>,
}

impl Effects {
    pub fn new(players: usize, cities: usize) -> Self {
        Self {
            players: vec![Slot::new(); players],
            cities: vec![Slot::new(); cities],
        }
    }
    pub fn player_changed(&mut self, id: PlayerId) {
        if id.is_none() {
            return;
        }
        if self.players.len() <= id.index() {
            self.players.resize_with(id.index() + 1, Slot::new);
        }
        self.players[id.index()].take();
        for slot in &mut self.cities {
            if slot.get().is_some_and(|c| c.owner == id) {
                slot.take();
            }
        }
    }
    pub fn city_changed(&mut self, id: CityId) {
        if id.is_none() {
            return;
        }
        if self.cities.len() <= id.index() {
            self.cities.resize_with(id.index() + 1, Slot::new);
        }
        self.cities[id.index()].take();
    }
}
fn holder(slot: &Slot, owner: PlayerId) -> &Holder {
    slot.get_or_init(|| {
        Arc::new(Holder {
            owner,
            values: Default::default(),
            kinds: OnceLock::new(),
        })
    })
}

pub(super) struct Table {
    pub scalars: Box<[i32; Channel::COUNT]>,
    pub yields: Vec<(Channel, Yields)>,
    pub flags: c6_core::BitMask128,
    pub flag_checks: Vec<(RuleFlag, &'static CompiledModifier)>,
    conditional: Vec<&'static CompiledModifier>,
}

fn settled(p: &Predicate) -> bool {
    use Predicate::*;
    match p {
        Always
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
        | UnitType(_)
        | UnitClass(_)
        | UnitDomain(_) => true,
        EstablishedPromotion(title) => *title != c6_rules::GovernorPromotion::LocalInformants,
        All(ps) | Any(ps) => ps.iter().all(settled),
        Not(p) => settled(p),
        _ => false,
    }
}

impl Table {
    fn build(ctx: Evaluation, target: TargetKind, rules: &'static CompiledRules) -> Self {
        let mut t = Self {
            scalars: Box::new([0; Channel::COUNT]),
            yields: Vec::new(),
            flags: Default::default(),
            flag_checks: Vec::new(),
            conditional: Vec::new(),
        };
        let leader = ctx.player.and_then(|p| p.leader);
        for m in rules
            .modifiers
            .effects(leader, target)
            .chain(rules.modifiers.abilities(leader))
        {
            let promotion = matches!(m.source, ModifierSource::Promotion(_));
            if !promotion && !ctx.attached(m) {
                continue;
            }
            let channel = m.def.channel;
            // A retained specialty requirement overrides the count until
            // the policy is detached. Nested count checks use current districts.
            let live = matches!(m.def.predicate, Predicate::SpecialtyDistricts(_))
                || promotion
                || !settled(&m.def.predicate)
                || matches!(channel, Channel::CityPower | Channel::BuildingYieldPercent)
                || district_bonus(m).is_some();
            if let ModifierOp::SetFlag(f) = m.def.op {
                if live {
                    t.flag_checks.push((f, m));
                } else if ctx.requirements(m) {
                    t.flags.insert(f as usize);
                }
            } else if live {
                t.conditional.push(m);
            } else if ctx.requirements(m) {
                let scalar = &mut t.scalars[channel as usize];
                match m.def.op {
                    ModifierOp::Add(n) if channel == Channel::StockpileCapacity => {
                        *scalar = scalar.saturating_add(ctx.state.game_speed().adjust(n))
                    }
                    ModifierOp::Add(n) | ModifierOp::AddPercent(n) => {
                        *scalar = scalar.saturating_add(n)
                    }
                    ModifierOp::AddYields(y) => {
                        if let Some(row) = t.yields.iter_mut().find(|row| row.0 == channel) {
                            row.1 += y;
                        } else {
                            t.yields.push((channel, y));
                        }
                    }
                    _ => t.conditional.push(m),
                }
            }
        }
        t.conditional.sort_by_key(|m| m.def.channel as u8);
        t
    }

    pub fn live<'s, 'a, 'r>(
        &'s self,
        ctx: Evaluation<'a, 'r>,
        channel: Channel,
    ) -> impl Iterator<Item = &'static CompiledModifier> + use<'s, 'a, 'r> {
        let start = self
            .conditional
            .partition_point(|m| (m.def.channel as u8) < channel as u8);
        self.conditional[start..]
            .iter()
            .copied()
            .take_while(move |m| m.def.channel == channel)
            .filter(move |m| {
                (!matches!(m.source, ModifierSource::Promotion(_)) || ctx.attached(m))
                    && ctx.requirements(m)
            })
    }
}

impl<'a> Evaluation<'a, '_> {
    pub(super) fn abilities(self) -> Option<&'a Table> {
        self.table(if self.unit.is_some() {
            TargetKind::Unit
        } else if self.city.is_some() {
            TargetKind::City
        } else {
            TargetKind::Player
        })
    }
    pub(super) fn table(self, target: TargetKind) -> Option<&'a Table> {
        use TargetKind::*;
        let p = self.player?;
        let s = self.state;
        let r = s.content.compiled();
        // An evaluation can supply hypothetical technology, ownership, or
        // production data. Only canonical holders have reusable totals.
        if !std::ptr::eq(self.rules, r)
            || !std::ptr::eq(s.players().get(p.id)?, p)
            || self.prior_city_state_bonus.is_some()
            || self.target.is_some()
        {
            return None;
        }
        let effects = &s.derived().effects;
        let player = || holder(&effects.players[p.id.index()], p.id);
        let (subject, index) = match target {
            Player if self.city.is_none() && self.unit.is_none() => (player(), 0),
            City if self.unit.is_none() => {
                let city = self.city?;
                if p.id != city.owner || !std::ptr::eq(s.cities().get(city.id)?, city) {
                    return None;
                }
                (holder(&effects.cities[city.id.index()], p.id), 0)
            }
            Plot if self.city.is_none() && self.unit.is_none() => {
                let city = self.plot.and_then(|plot| s.board().city_owner(plot));
                let owner = match city {
                    Some(id) if s.cities().get(id)?.owner == p.id => {
                        holder(&effects.cities[id.index()], p.id)
                    }
                    Some(_) => return None,
                    None => player(),
                };
                (owner, 1)
            }
            Unit | Combat if self.city.is_none() => {
                let u = self.unit?;
                let kinds = player()
                    .kinds
                    .get_or_init(|| vec![Slot::new(); r.units.len()]);
                (
                    holder(kinds.get(u.kind.index())?, p.id),
                    usize::from(target == Combat),
                )
            }
            _ => return None,
        };
        Some(subject.values[index].get_or_init(|| Table::build(self, target, r)))
    }
}
