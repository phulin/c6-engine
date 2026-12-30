//! A table belongs to a player, city or individual unit. It never captures a
//! particular fight, work, production order or trade partner.
use super::*;
use c6_core::UnitId;
use c6_rules::RuleFlag;
use std::sync::Arc;

type Slot = Option<Arc<[Table; 2]>>;
#[derive(Clone, Default)]
pub(crate) struct Effects {
    players: Vec<Slot>,
    cities: Vec<Slot>,
    units: Vec<Option<Arc<UnitEffects>>>,
}

impl Effects {
    pub(crate) fn refresh_player(&mut self, s: &GameState, id: PlayerId) {
        let r = s.content.compiled();
        let ctx = Evaluation::for_player(r, s, id);
        self.players.resize(s.players().slot_count(), None);
        self.players[id.index()] = Some(Arc::new([
            Table::build(ctx, TargetKind::Player, r),
            Table::build(ctx, TargetKind::Plot, r),
        ]));
    }

    pub(crate) fn concert_effects(&self, id: UnitId) -> &[c6_rules::ConcertEffect] {
        &self.units[id.index()].as_ref().unwrap().concerts
    }

    pub(crate) fn refresh_units(&mut self, s: &GameState, id: PlayerId) {
        let Some(p) = s.players().get(id) else { return };
        for &uid in &p.units {
            self.refresh_unit(s, uid);
        }
    }

    pub(crate) fn refresh_city(&mut self, s: &GameState, id: CityId) {
        self.cities.resize(s.cities().slot_count(), None);
        let slot = &mut self.cities[id.index()];
        let Some(c) = s.cities().get(id) else {
            *slot = None;
            return;
        };
        let r = s.content.compiled();
        let city = Evaluation::for_city(r, s, c.owner, id);
        let mut plot = Evaluation::for_player(r, s, c.owner);
        plot.plot = Some(c.plot);
        *slot = Some(Arc::new([
            Table::build(city, TargetKind::City, r),
            Table::build(plot, TargetKind::Plot, r),
        ]));
    }
    pub(crate) fn refresh_unit(&mut self, s: &GameState, id: UnitId) {
        self.units.resize(s.units().slot_count(), None);
        self.units[id.index()] = s.units().get(id).map(|u| {
            let r = s.content.compiled();
            let ctx = Evaluation::for_unit(r, s, u, u.plot);
            let mut effects = UnitEffects {
                unit: Table::build(ctx, TargetKind::Unit, r),
                combat: Table::build(ctx, TargetKind::Combat, r),
                grants: Vec::new(),
                concerts: Vec::new(),
            };
            for index in u.promotions.iter_ones() {
                effects.grant(&ctx, index);
            }
            Arc::new(effects)
        });
    }

    pub(crate) fn set_formation(&mut self, id: UnitId, strengths: [(Channel, i32); 3]) {
        let effects = Arc::make_mut(self.units[id.index()].as_mut().unwrap());
        for (channel, strength) in strengths {
            effects.unit.scalars[channel as usize] = strength;
        }
    }

    pub(crate) fn grant_promotion(&mut self, s: &GameState, id: UnitId, index: usize) {
        let u = s.units().get(id).unwrap();
        let ctx = Evaluation::for_unit(s.content.compiled(), s, u, u.plot);
        Arc::make_mut(self.units[id.index()].as_mut().unwrap()).grant(&ctx, index);
    }
}

#[derive(Clone)]
struct UnitEffects {
    unit: Table,
    combat: Table,
    // Individual contributions are also needed by source-wise queries.
    grants: Vec<&'static CompiledModifier>,
    concerts: Vec<c6_rules::ConcertEffect>,
}

impl UnitEffects {
    fn grant(&mut self, ctx: &Evaluation<'_, 'static>, index: usize) {
        let Some(p) = ctx.rules.promotions.get(index) else {
            return;
        };
        self.concerts.extend(p.concert);
        for m in ctx.rules.modifiers.promotion(p.kind) {
            self.grants.push(m);
            let table = if m.def.target == TargetKind::Combat {
                &mut self.combat
            } else {
                &mut self.unit
            };
            table.add(ctx, m);
        }
    }
}

#[derive(Clone)]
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
            if ctx.attached(m) {
                t.add(&ctx, m);
            }
        }
        t
    }

    fn add(&mut self, ctx: &Evaluation, m: &'static CompiledModifier) {
        let channel = m.def.channel;
        // A retained specialty requirement overrides the count until
        // the policy is detached. Nested count checks use current districts.
        let live = matches!(m.def.predicate, Predicate::SpecialtyDistricts(_))
            || !settled(&m.def.predicate)
            || matches!(channel, Channel::CityPower | Channel::BuildingYieldPercent)
            || district_bonus(m).is_some();
        if let ModifierOp::SetFlag(f) = m.def.op {
            if live {
                self.flag_checks.push((f, m));
            } else if ctx.requirements(m) {
                self.flags.insert(f as usize);
            }
        } else if live {
            self.insert_row(m);
        } else if ctx.requirements(m) {
            let scalar = &mut self.scalars[channel as usize];
            match m.def.op {
                ModifierOp::Add(n) if channel == Channel::StockpileCapacity => {
                    *scalar = scalar.saturating_add(ctx.state.game_speed().adjust(n))
                }
                ModifierOp::Add(n) | ModifierOp::AddPercent(n) => {
                    *scalar = scalar.saturating_add(n)
                }
                ModifierOp::AddYields(y) => {
                    if let Some(row) = self.yields.iter_mut().find(|row| row.0 == channel) {
                        row.1 += y;
                    } else {
                        self.yields.push((channel, y));
                    }
                }
                _ => self.insert_row(m),
            }
        }
    }

    fn insert_row(&mut self, m: &'static CompiledModifier) {
        let i = self
            .conditional
            .partition_point(|row| row.def.channel as u8 <= m.def.channel as u8);
        self.conditional.insert(i, m);
    }

    pub fn rows(&self, channel: Channel) -> impl Iterator<Item = &'static CompiledModifier> + '_ {
        let start = self
            .conditional
            .partition_point(|m| (m.def.channel as u8) < channel as u8);
        self.conditional[start..]
            .iter()
            .copied()
            .take_while(move |m| m.def.channel == channel)
    }

    pub fn live<'s, 'a, 'r>(
        &'s self,
        ctx: &'s Evaluation<'a, 'r>,
        channel: Channel,
    ) -> impl Iterator<Item = &'static CompiledModifier> + use<'s, 'a, 'r> {
        self.rows(channel).filter(move |m| ctx.requirements(m))
    }
}

impl<'a> Evaluation<'a, '_> {
    fn unit_effects(&self) -> Option<&'a UnitEffects> {
        let u = self.unit?;
        self.state
            .derived()
            .effects
            .units
            .get(u.id.index())?
            .as_deref()
    }

    pub(super) fn grants(&self) -> &'a [&'static CompiledModifier] {
        self.unit_effects().map_or(&[], |e| &e.grants)
    }

    pub(super) fn abilities(&self) -> Option<&'a Table> {
        self.table(if self.unit.is_some() {
            TargetKind::Unit
        } else if self.city.is_some() {
            TargetKind::City
        } else {
            TargetKind::Player
        })
    }
    pub(super) fn table(&self, target: TargetKind) -> Option<&'a Table> {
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
                let u = self.unit?;
                let current = s.units().get(u.id)?;
                if current.kind != u.kind || current.owner != p.id {
                    return None;
                }
                let effects = self.unit_effects()?;
                Some(if target == Combat {
                    &effects.combat
                } else {
                    &effects.unit
                })
            }
            _ => None,
        }
    }
}
