//! A table belongs to a player, city or unit kind. It never captures a
//! particular fight, work, production order, promotion or trade partner.
use super::*;
use c6_rules::RuleFlag;
use std::sync::Arc;

type Slot = Option<Arc<[Table; 2]>>;
#[derive(Clone, Default)]
pub(crate) struct Effects {
    players: Vec<Slot>,
    cities: Vec<Slot>,
    kinds: Vec<Vec<Slot>>,
}

impl Effects {
    pub(crate) fn updated(
        &self,
        s: &GameState,
        players: impl Fn(PlayerId) -> bool,
        cities: impl Fn(CityId) -> bool,
        units: &[c6_core::UnitId],
    ) -> Self {
        use TargetKind::*;
        let r = s.content.compiled();
        let mut out = self.clone();
        out.players.resize(s.players().slot_count(), None);
        out.kinds.resize_with(out.players.len(), Vec::new);
        out.cities.resize(s.cities().slot_count(), None);
        for (id, p) in s.players().iter() {
            if !players(id) {
                continue;
            }
            let ctx = Evaluation::for_player(r, s, id);
            out.players[id.index()] = Some(Arc::new([
                Table::build(ctx, Player, r),
                Table::build(ctx, Plot, r),
            ]));
            out.kinds[id.index()] = vec![None; r.units.len()];
            for &uid in &p.units {
                out.add_kind(s, uid);
            }
        }
        for &uid in units {
            out.add_kind(s, uid);
        }
        for (id, slot) in out.cities.iter_mut().enumerate() {
            let id = CityId::from_index(id);
            let Some(c) = s.cities().get(id) else {
                *slot = None;
                continue;
            };
            if !players(c.owner) && !cities(id) {
                continue;
            }
            let city = Evaluation::for_city(r, s, c.owner, id);
            let mut plot = Evaluation::for_player(r, s, c.owner);
            plot.plot = Some(c.plot);
            *slot = Some(Arc::new([
                Table::build(city, City, r),
                Table::build(plot, Plot, r),
            ]));
        }
        out
    }
    fn add_kind(&mut self, s: &GameState, id: c6_core::UnitId) {
        let Some(u) = s.units().get(id) else { return };
        let Some(slot) = self
            .kinds
            .get_mut(u.owner.index())
            .and_then(|v| v.get_mut(u.kind.index()))
        else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let r = s.content.compiled();
        let ctx = Evaluation::for_unit(r, s, u, u.plot);
        *slot = Some(Arc::new([
            Table::build(ctx, TargetKind::Unit, r),
            Table::build(ctx, TargetKind::Combat, r),
        ]));
    }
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
        let player = effects.players.get(p.id.index())?.as_deref()?;
        match target {
            Player if self.city.is_none() && self.unit.is_none() => Some(&player[0]),
            City if self.unit.is_none() => {
                let city = self.city?;
                if p.id != city.owner || !std::ptr::eq(s.cities().get(city.id)?, city) {
                    return None;
                }
                Some(&effects.cities.get(city.id.index())?.as_ref()?[0])
            }
            Plot if self.city.is_none() && self.unit.is_none() => {
                let owner = match self.plot.and_then(|plot| s.board().city_owner(plot)) {
                    Some(id) if s.cities().get(id)?.owner == p.id => {
                        effects.cities.get(id.index())?.as_deref()?
                    }
                    Some(_) => return None,
                    None => player,
                };
                Some(&owner[1])
            }
            Unit | Combat if self.city.is_none() => {
                let pair = effects.kinds[p.id.index()]
                    .get(self.unit?.kind.index())?
                    .as_ref()?;
                Some(&pair[usize::from(target == Combat)])
            }
            _ => None,
        }
    }
}
