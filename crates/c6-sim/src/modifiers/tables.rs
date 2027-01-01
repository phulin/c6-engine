//! A table belongs to a player, city or individual unit. It never captures a
//! particular fight, production order or trade partner.
use super::*;
use crate::progression::great_people::military::CommandGroup;
use c6_core::UnitId;
use c6_rules::{
    RuleFlag,
    training::{Training, TrainingFlags},
};
use std::sync::Arc;

type Slot = Option<Arc<[Table; 2]>>;
#[derive(Clone, Default)]
pub(crate) struct Effects {
    players: Vec<Slot>,
    pub(crate) pressure_governors: c6_core::BitMask64,
    cities: Vec<Slot>,
    units: Vec<Option<Arc<UnitEffects>>>,
}

impl Effects {
    // Only these leaders and titles can project governor loyalty.
    // Posting, establishment and distance are checked at the receiving city.
    pub(crate) fn pressure_titles(&mut self, p: &crate::state::Player) {
        use c6_rules::GovernorPromotion::{Emissary, GarrisonCommander};
        if p.leader == Some(c6_rules::Leader::Lautaro)
            || [Emissary, GarrisonCommander]
                .into_iter()
                .any(|t| p.governors.earned[t.governor() as usize] & t.bit() != 0)
        {
            self.pressure_governors.insert(p.id.index());
        } else {
            self.pressure_governors.remove(p.id.index());
        }
    }

    pub(crate) fn refresh_player(&mut self, s: &GameState, id: PlayerId) {
        let ctx = Evaluation::for_player(s, id);
        if let Some(p) = ctx.player {
            self.pressure_titles(p);
        }
        self.players.resize(s.players().slot_count(), None);
        self.players[id.index()] = Some(Arc::new([
            Table::build(ctx, TargetKind::Player),
            Table::build(ctx, TargetKind::Plot),
        ]));
    }

    pub(crate) fn unit(&self, id: UnitId) -> Option<&UnitEffects> {
        self.units.get(id.index())?.as_deref()
    }

    pub(crate) fn unit_mut(&mut self, id: UnitId) -> &mut UnitEffects {
        Arc::make_mut(self.units[id.index()].as_mut().unwrap())
    }

    pub(crate) fn refresh_units(&mut self, s: &GameState, id: PlayerId) {
        let Some(p) = s.players().get(id) else { return };
        for &uid in &p.units {
            self.refresh_unit(s, uid);
        }
    }

    pub(crate) fn change_units(
        &mut self,
        state: &GameState,
        id: PlayerId,
        edit: c6_rules::modifier::CityChange,
    ) {
        let player = state.players().get(id).unwrap();
        for row in state.rules().modifiers.changed_rows(edit, player.leader) {
            let combat = match row.def.op {
                ModifierOp::SetFlag(_) => false,
                _ if row.def.target == TargetKind::Unit => false,
                _ if row.def.target == TargetKind::Combat => true,
                _ => continue,
            };
            let live = Table::live_row(row);
            for &uid in &player.units {
                let ctx = Evaluation::for_unit(state, uid);
                let enable = ctx.attached(row) && (live || ctx.requirements(row));
                let effects = self.unit(uid).unwrap();
                let table = if combat {
                    &effects.combat
                } else {
                    &effects.unit
                };
                if table.installed.contains(row.edit_slot) != enable {
                    let u = self.unit_mut(uid);
                    let table = if combat { &mut u.combat } else { &mut u.unit };
                    table.change(&ctx, row, enable);
                }
            }
        }
    }

    fn city_plots<'a>(s: &'a GameState, c: &crate::state::City) -> Evaluation<'a> {
        let mut ctx = Evaluation::for_player(s, c.owner);
        // Founding inside existing borders installs the new city's tables
        // before the previous working city releases the center.
        ctx.plot = (s.board().city_owner(c.plot) == Some(c.id)).then_some(c.plot);
        ctx
    }

    pub(crate) fn refresh_city(&mut self, s: &GameState, id: CityId) {
        self.cities.resize(s.cities().slot_count(), None);
        let slot = &mut self.cities[id.index()];
        let city = Evaluation::for_city(s, id);
        let Some(c) = city.city else {
            *slot = None;
            return;
        };
        let table = Table::build(city, TargetKind::City);
        let plot = Self::city_plots(s, c);
        *slot = Some(Arc::new([table, Table::build(plot, TargetKind::Plot)]));
    }

    pub(crate) fn change_city(
        &mut self,
        s: &GameState,
        id: CityId,
        edit: c6_rules::modifier::CityChange,
    ) {
        let city = Evaluation::for_city(s, id);
        let Some(c) = city.city else { return };
        let Some(pair) = self.cities.get_mut(id.index()).and_then(Option::as_mut) else {
            // A city's initial territory is attached before its tables exist.
            return;
        };
        let plot = Self::city_plots(s, c);
        for m in s
            .rules()
            .modifiers
            .changed_rows(edit, city.player.unwrap().leader)
        {
            if matches!(m.def.target, TargetKind::Unit | TargetKind::Combat)
                && !matches!(m.def.op, ModifierOp::SetFlag(_))
            {
                continue;
            }
            let tile =
                m.def.target == TargetKind::Plot && !matches!(m.def.op, ModifierOp::SetFlag(_));
            let ctx = if tile { &plot } else { &city };
            let attached = ctx.attached(m);
            if attached || pair[tile as usize].installed.contains(m.edit_slot) {
                Arc::make_mut(pair)[tile as usize].change(ctx, m, attached);
            }
        }
    }

    // Only the percentage channels use the global loyalty bands. The
    // Monument's flat culture also depends on its operating status.
    pub(crate) fn change_loyalty(
        &mut self,
        rules: &c6_rules::CompiledRules,
        city: CityId,
        old: i16,
        new: i16,
    ) {
        let Some(slot) = self.cities[city.index()].as_mut() else {
            return;
        };
        for channel in [Channel::YieldPercent, Channel::LoyaltyGrowthPercent] {
            for row in rules.modifiers.slice(TargetKind::City, channel) {
                if let (Predicate::CityLoyalty { min, max }, ModifierOp::AddPercent(amount)) =
                    (&row.def.predicate, &row.def.op)
                {
                    let band = *min..=*max;
                    let delta = i32::from(band.contains(&new)) - i32::from(band.contains(&old));
                    if delta != 0 {
                        Arc::make_mut(slot)[0].scalars[channel as usize] += amount * delta;
                    }
                }
            }
        }
    }

    pub(crate) fn refresh_unit(&mut self, s: &GameState, id: UnitId) {
        self.units.resize(s.units().slot_count(), None);
        let ctx = Evaluation::for_unit(s, id);
        self.units[id.index()] = ctx.unit.map(|u| {
            let mut effects = UnitEffects {
                unit: Table::build(ctx, TargetKind::Unit),
                combat: Table::build(ctx, TargetKind::Combat),
                command: CommandGroup::for_unit(s, u),
                hill_strength: 0,
                district_strength: 0,
                passage: false,
                grants: Vec::new(),
                concerts: Vec::new(),
            };
            let grants = s.unit_grants(id);
            effects.training_changed(TrainingFlags::default(), grants.training);
            effects.add_movement(grants.sea_movement);
            effects.change_experience(0, grants.experience_percent);
            for index in u.promotions.iter_ones() {
                effects.grant(&ctx, index);
            }
            Arc::new(effects)
        });
    }

    pub(crate) fn change_governance(
        &mut self,
        state: &GameState,
        id: PlayerId,
        changes: &[(&'static CompiledModifier, bool)],
    ) {
        let player = state.players().get(id).unwrap();
        for &(m, add) in changes {
            use TargetKind::*;
            let flags = matches!(m.def.op, ModifierOp::SetFlag(_));
            let target = m.def.target;
            if flags || matches!(target, Player | Plot) {
                let tables = Arc::make_mut(self.players[id.index()].as_mut().unwrap());
                tables[usize::from(target == Plot && !flags)].change(
                    &Evaluation::for_player(state, id),
                    m,
                    add,
                );
            }
            if flags || matches!(target, City | Plot) {
                for &city in &player.cities {
                    let tables = Arc::make_mut(self.cities[city.index()].as_mut().unwrap());
                    if target == Plot && !flags {
                        let mut ctx = Evaluation::for_player(state, id);
                        ctx.plot = Some(state.cities().get(city).unwrap().plot);
                        tables[1].change(&ctx, m, add);
                    } else {
                        tables[0].change(&Evaluation::for_city(state, city), m, add);
                    }
                }
            }
            if flags || matches!(target, Unit | Combat) {
                for &uid in &player.units {
                    let u = self.unit_mut(uid);
                    let table = if target == Combat && !flags {
                        &mut u.combat
                    } else {
                        &mut u.unit
                    };
                    table.change(&Evaluation::for_unit(state, uid), m, add);
                }
            }
        }
    }

    pub(crate) fn set_formation(&mut self, id: UnitId, strengths: [(Channel, i32); 3]) {
        let effects = self.unit_mut(id);
        for (channel, strength) in strengths {
            effects.unit.scalars[channel as usize] = strength;
        }
    }

    pub(crate) fn grant_promotion(&mut self, s: &GameState, id: UnitId, index: usize) {
        self.unit_mut(id).grant(&Evaluation::for_unit(s, id), index);
    }
}

#[derive(Clone)]
pub(crate) struct UnitEffects {
    pub(crate) command: Option<CommandGroup>,
    pub(crate) hill_strength: i32,
    pub(crate) district_strength: i32,
    pub(crate) passage: bool,
    unit: Table,
    combat: Table,
    // Individual contributions are also needed by source-wise queries.
    grants: Vec<&'static CompiledModifier>,
    pub(crate) concerts: Vec<c6_rules::ConcertEffect>,
}

impl UnitEffects {
    pub(crate) fn add_movement(&mut self, change: i32) {
        self.unit.scalars[Channel::MovementAllowance as usize] += change;
    }

    pub(crate) fn change_experience(&mut self, old: i32, new: i32) {
        self.unit.change_experience(old, new);
    }

    pub(crate) fn training_changed(&mut self, old: TrainingFlags, new: TrainingFlags) {
        if old == new {
            return;
        }
        self.add_movement(new.movement() - old.movement());
        self.change_experience(old.xp_bonus(), new.xp_bonus());
        self.unit.scalars[Channel::Healing as usize] += new.healing() - old.healing();
        self.combat.scalars[Channel::CombatStrength as usize] +=
            new.strength(false) - old.strength(false);
        self.district_strength = 4 * i32::from(new.has(Training::Montilla));
        self.hill_strength = new.strength(true) - new.strength(false);
        self.passage = new.has(Training::ArchaeologistPassage);
        let hills = &mut self.unit.flags[RuleFlag::IgnoreHills as usize];
        *hills = *hills - u8::from(old.ignores_hills()) + u8::from(new.ignores_hills());
    }

    fn grant(&mut self, ctx: &Evaluation<'_>, index: usize) {
        let Some(p) = ctx.state.rules().promotions.get(index) else {
            return;
        };
        self.concerts.extend(p.concert);
        for m in ctx.state.rules().modifiers.promotion(p.kind) {
            self.grants.push(m);
            let table = if m.def.target == TargetKind::Combat {
                &mut self.combat
            } else {
                &mut self.unit
            };
            table.change(ctx, m, true);
        }
    }
}

#[derive(Clone)]
pub(super) struct Table {
    // Source changes arrive after the write. Retain the previous membership
    // so a lost prerequisite removes exactly the previously applied row.
    installed: c6_core::BitSet,
    pub scalars: Box<[i32; Channel::COUNT]>,
    pub yields: Vec<(Channel, Yields)>,
    // Independent grants can supply the same ability.
    pub flags: [u8; RuleFlag::COUNT],
    pub experience_q8: i32,
    pub flag_checks: Vec<(RuleFlag, &'static CompiledModifier)>,
    // Offsets into the installed rows by channel. Each row comes from
    // the fixed catalog, which fits in u16 even before filtering.
    offsets: [u16; Channel::COUNT + 1],
    conditional: Vec<&'static CompiledModifier>,
}

// These channels need individual sources for attribution, per-effect
// rounding, or predicates about the item being priced.
pub(super) fn itemized(channel: Channel) -> bool {
    use Channel::*;
    matches!(
        channel,
        TourismFlat
            | GrowthPercent
            | GreatPersonFlat
            | CityPower
            | UnitProductionPercent
            | CityUnitProductionPercent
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

impl Table {
    fn build(ctx: Evaluation, target: TargetKind) -> Self {
        let rules = ctx.state.rules();
        let mut t = Self {
            installed: c6_core::BitSet::new(if target != TargetKind::Player {
                rules.modifiers.edit_slots
            } else {
                0
            }),
            scalars: Box::new([0; Channel::COUNT]),
            yields: Vec::new(),
            flags: [0; RuleFlag::COUNT],
            experience_q8: 0,
            flag_checks: Vec::new(),
            offsets: [0; Channel::COUNT + 1],
            conditional: Vec::new(),
        };
        let leader = ctx.player.and_then(|p| p.leader);
        for m in rules.modifiers.effects(leader, target) {
            if ctx.attached(m) {
                t.change(&ctx, m, true);
            }
        }
        // Evaluation::abilities always uses the player, city or unit table.
        if matches!(
            target,
            TargetKind::Player | TargetKind::City | TargetKind::Unit
        ) {
            for m in rules.modifiers.abilities(leader) {
                if ctx.attached(m) {
                    t.change(&ctx, m, true);
                }
            }
        }
        t
    }

    // Each source rounds down independently, including the upgrade carry.
    fn change_experience(&mut self, old: i32, new: i32) {
        let q8 = |percent: i32| (percent * 256).div_euclid(100);
        self.scalars[Channel::ExperiencePercent as usize] += new - old;
        self.experience_q8 += q8(new) - q8(old);
    }

    // These city effects need individual rows for source attribution and Q8
    // rounding, but none of their requirements depend on the current query.
    fn fixed_sources(channel: Channel) -> bool {
        matches!(
            channel,
            Channel::GreatPersonFlat | Channel::SpaceProductionPercent
        )
    }

    fn eligible(ctx: &Evaluation, m: &CompiledModifier) -> bool {
        // Reject inactive empire grants before retaining plot and order tests.
        if matches!(m.def.target, TargetKind::Plot | TargetKind::Player)
            && let Predicate::All(parts) = &m.def.predicate
        {
            return parts.iter().all(|p| match p {
                Predicate::GoldenDedication(_) => ctx.matches(p),
                Predicate::InWonderCity(_) if m.def.target == TargetKind::Plot => ctx.matches(p),
                // Inland exceptions still need the queried plot.
                Predicate::ReceivesCityStateBonus(k @ c6_rules::CityState::Auckland) => {
                    ctx.state.has_city_state_bonus(ctx.owner(), *k)
                }
                _ => true,
            });
        }
        // Check city-wide prerequisites once, before retaining any
        // per-district or per-order conditions. A retained
        // district bonus can override HasDistrict after a transfer.
        if m.def.target == TargetKind::City
            && let Some(city) = ctx.city
        {
            if Self::fixed_sources(m.def.channel) {
                return ctx.requirements(m);
            }
            let major = ctx.player.unwrap().kind == PlayerKind::Major;
            match &m.def.predicate {
                Predicate::All(parts)
                    if parts.iter().any(|p| match p {
                        Predicate::CityStatePlayer | Predicate::CityStateOfCategory(_) => {
                            ctx.player.unwrap().kind != PlayerKind::CityState
                        }
                        Predicate::InWonderCity(_) => !ctx.matches(p),
                        Predicate::HasBuilding(_)
                        | Predicate::GoldenDedication(_)
                        | Predicate::HasTech(_)
                        | Predicate::Retired(_)
                        | Predicate::EstablishedPromotion(_)
                            if settled(p) =>
                        {
                            !ctx.matches(p)
                        }
                        // The two inland exceptions depend on the specific plot,
                        // so test only the empire grant here.
                        Predicate::ReceivesCityStateBonus(
                            k @ (c6_rules::CityState::NanMadol | c6_rules::CityState::Auckland),
                        ) => !ctx.state.has_city_state_bonus(city.owner, *k),
                        Predicate::ReceivesCityStateBonus(_) => !ctx.matches(p),
                        _ => false,
                    }) =>
                {
                    return false;
                }
                Predicate::MajorHandicap { .. } if !major => return false,
                Predicate::EstablishedPromotion(_) if m.def.channel == Channel::GrowthPercent => {
                    return ctx.requirements(m);
                }
                Predicate::InWonderCity(_) | Predicate::Retired(_) | Predicate::HasCivic(_)
                    if m.def.channel == Channel::TourismFlat =>
                {
                    return ctx.requirements(m);
                }
                _ => {}
            }
        }
        true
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

    fn change(&mut self, ctx: &Evaluation, m: &'static CompiledModifier, add: bool) {
        let channel = m.def.channel;
        let live = Self::live_row(m);
        let tracked = m.edit_slot != usize::MAX && !self.installed.is_empty();
        let eligible = || Self::eligible(ctx, m) && (live || ctx.requirements(m));
        let add = if tracked {
            let enable = add && eligible();
            if enable {
                if !self.installed.insert(m.edit_slot) {
                    return;
                }
            } else if !self.installed.remove(m.edit_slot) {
                return;
            }
            enable
        } else {
            if !eligible() {
                return;
            }
            add
        };
        if channel == Channel::ExperiencePercent {
            let amount = ctx.scalar_rows(channel, 0, std::iter::once(m), |_, _| {});
            if add {
                self.change_experience(0, amount);
            } else {
                self.change_experience(amount, 0);
            }
        } else if let ModifierOp::SetFlag(f) = m.def.op {
            if live {
                if add {
                    self.flag_checks.push((f, m));
                } else {
                    self.flag_checks.retain(|&(_, row)| !std::ptr::eq(m, row));
                }
            } else {
                let count = &mut self.flags[f as usize];
                if add {
                    *count += 1;
                } else {
                    *count -= 1;
                }
            }
        } else if live {
            self.change_row(m, add);
        } else {
            let scalar = &mut self.scalars[channel as usize];
            let adjust = |n| {
                if add {
                    scalar.saturating_add(n)
                } else {
                    scalar.saturating_sub(n)
                }
            };
            match m.def.op {
                ModifierOp::Add(n) if channel == Channel::StockpileCapacity => {
                    *scalar = adjust(ctx.state.game_speed().adjust(n))
                }
                ModifierOp::Add(n) | ModifierOp::AddPercent(n) => *scalar = adjust(n),
                ModifierOp::HandicapScale { .. } => {
                    *scalar = adjust(ctx.scalar_rows(channel, 0, std::iter::once(m), |_, _| {}));
                }
                ModifierOp::AddYields(_) | ModifierOp::HandicapYields { .. } => {
                    let y = match m.def.op {
                        ModifierOp::AddYields(y) => y,
                        _ => ctx.sum_entries(std::iter::once(m), channel, None),
                    };
                    if let Some(row) = self.yields.iter_mut().find(|row| row.0 == channel) {
                        if add {
                            row.1 += y;
                        } else {
                            row.1 -= y;
                        }
                    } else {
                        self.yields.push((channel, y));
                    }
                }
                _ => self.change_row(m, add),
            }
        }
    }

    #[inline]
    pub(super) fn base_yields(&self, channel: Channel) -> Yields {
        self.yields
            .iter()
            .find(|row| row.0 == channel)
            .map_or(Yields::ZERO, |row| row.1)
    }

    pub(super) fn has_rows(&self, channel: Channel) -> bool {
        let i = channel as usize;
        self.offsets[i] != self.offsets[i + 1]
    }

    fn change_row(&mut self, m: &'static CompiledModifier, add: bool) {
        let index = m.def.channel as usize;
        let start = usize::from(self.offsets[index]);
        let end = usize::from(self.offsets[index + 1]);
        if add {
            // All rows refer to the same compiled entries allocation. Preserve
            // catalog order within each channel even when a card is reinserted.
            // Promotions follow the base rows in grant order.
            let order = |r: &CompiledModifier| {
                if matches!(r.source, ModifierSource::Promotion(_)) {
                    usize::MAX
                } else {
                    std::ptr::from_ref(r).addr()
                }
            };
            let i = self.conditional[start..end].partition_point(|row| order(row) <= order(m));
            self.conditional.insert(start + i, m);
            for offset in &mut self.offsets[index + 1..] {
                *offset += 1;
            }
        } else if start != end {
            let old = self.conditional.len();
            self.conditional.retain(|row| !std::ptr::eq(*row, m));
            let removed = (old - self.conditional.len()) as u16;
            for offset in &mut self.offsets[index + 1..] {
                *offset -= removed;
            }
        }
    }

    #[inline]
    pub fn rows(&self, channel: Channel) -> impl Iterator<Item = &'static CompiledModifier> + '_ {
        let i = channel as usize;
        self.conditional[usize::from(self.offsets[i])..usize::from(self.offsets[i + 1])]
            .iter()
            .copied()
    }

    pub fn live<'s, 'a>(
        &'s self,
        ctx: &'s Evaluation<'a>,
        channel: Channel,
    ) -> impl Iterator<Item = &'static CompiledModifier> + use<'s, 'a> {
        self.rows(channel).filter(move |m| {
            (m.def.target == TargetKind::City && Self::fixed_sources(channel))
                || ctx.requirements(m)
        })
    }
}

impl<'a> Evaluation<'a> {
    // A proposed unit changes requirements, never the city's attachments.
    pub(super) fn city_table(&self) -> Option<&'a Table> {
        Self {
            target: None,
            ..*self
        }
        .table(TargetKind::City)
    }

    pub(crate) fn city_sources(
        &self,
        channel: Channel,
    ) -> impl Iterator<Item = &'static CompiledModifier> + '_ {
        let table = self.city_table();
        table
            .into_iter()
            .flat_map(move |t| t.live(self, channel))
            .chain(
                table
                    .is_none()
                    .then(|| self.matching(TargetKind::City, channel))
                    .into_iter()
                    .flatten(),
            )
    }

    fn unit_effects(&self) -> Option<&'a UnitEffects> {
        self.state.derived().effects.unit(self.unit?.id)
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
    #[inline]
    pub(super) fn table(&self, target: TargetKind) -> Option<&'a Table> {
        use TargetKind::*;
        let p = self.player?;
        let s = self.state;
        if self.target.is_some() {
            return None;
        }
        let effects = &s.derived().effects;
        let player = effects.players.get(p.id.index())?.as_deref()?;
        match target {
            Player if self.city.is_none() && self.unit.is_none() => Some(&player[0]),
            City if self.unit.is_none() => {
                let city = self.city?;
                if p.id != city.owner {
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

#[test]
fn city_changes_match_fresh_tables_through_policy_and_source_removal() {
    use c6_core::{BuildingKind, GovernmentKind, PolicyKind, UnitId};
    use c6_rules::{GovernorKind, Terrain};
    let mut state = GameState::new(
        crate::state::Board::new(12, 12, true, Terrain::Grassland),
        Default::default(),
    );
    let mut runtime = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut runtime);
    let owner = w.add_player(String::new(), PlayerKind::Major, GovernmentKind::Chiefdom);
    let site = crate::lifecycle::apply_found_city(
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(78),
        String::new(),
    );
    let check = |s: &GameState, site: CityId| {
        let mut fresh = Effects::default();
        fresh.refresh_city(s, site);
        let current = s.derived().effects.cities[site.index()].as_ref().unwrap();
        for (actual, expected) in current
            .iter()
            .zip(fresh.cities[site.index()].as_ref().unwrap().iter())
        {
            assert_eq!(actual.installed, expected.installed);
            assert_eq!(actual.scalars, expected.scalars);
            assert_eq!(actual.flags, expected.flags);
            assert_eq!(actual.conditional, expected.conditional);
            assert_eq!(actual.offsets, expected.offsets);
            for row in &actual.conditional {
                let channel = row.def.channel;
                assert!(actual.rows(channel).any(|m| std::ptr::eq(m, *row)));
                assert!(actual.rows(channel).all(|m| m.def.channel == channel));
            }
            for (channel, _) in actual.yields.iter().chain(&expected.yields) {
                let value = |table: &Table| {
                    table
                        .yields
                        .iter()
                        .find(|r| r.0 == *channel)
                        .map_or(Yields::ZERO, |r| r.1)
                };
                assert_eq!(value(actual), value(expected), "{channel:?}");
            }
        }
    };
    w.set_active_policies(owner, vec![PolicyKind::NobelPrize, PolicyKind::SportsMedia]);
    for kind in [
        BuildingKind::University,
        BuildingKind::WaterMill,
        BuildingKind::Stadium,
    ] {
        w.add_city_building(site, kind);
        check(w.state(), site);
        w.set_city_building_pillaged(site, kind, true);
        check(w.state(), site);
        w.add_city_building(site, kind);
        check(w.state(), site);
    }
    w.appoint_governor(owner, GovernorKind::Pingala);
    w.assign_governor(owner, GovernorKind::Pingala, site);
    w.set_governor_site_turns(owner, GovernorKind::Pingala, 0);
    check(w.state(), site);
    w.set_active_policies(owner, Vec::new());
    w.remove_city_building(site, BuildingKind::University);
    w.unassign_governor(owner, site);
    check(w.state(), site);

    // Seed 54. A new city on the old city's land must not inherit its mill.
    let center = PlotId::new(82);
    w.claim_plot_for_city(site, center);
    let second =
        crate::lifecycle::apply_found_city(&mut w, owner, UnitId::NONE, center, String::new());
    check(w.state(), second);
    // Seed 55. The founder gets the Holy Site trigger even in a city
    // with no majority and no followers.
    w.register_religion(crate::state::Religion {
        id: c6_core::ReligionId::NONE,
        founder: owner,
        holy_city: site,
        founder_belief: c6_core::BeliefId::NONE,
        follower_belief: c6_core::BeliefId::WarriorMonks,
        worship: None,
        enhancer: None,
    });
    assert!(Evaluation::for_city(w.state(), second).has_flag(RuleFlag::HolySiteBomb));
    check(w.state(), second);

    // The new owner gets empire grants even while placement temporarily
    // removes and reattaches the captured city's buildings.
    let recipient = w.add_player(String::new(), PlayerKind::Major, GovernmentKind::Chiefdom);
    let third = crate::lifecycle::apply_found_city(
        &mut w,
        recipient,
        UnitId::NONE,
        PlotId::new(13),
        String::new(),
    );
    w.add_city_building(site, BuildingKind::GovTall);
    w.complete_wonder(c6_core::WonderKind::GreatLighthouse, site, PlotId::new(77));
    w.transfer_city(site, recipient);
    let check_all = |s: &GameState| {
        for id in [site, second, third] {
            check(s, id);
        }
    };
    check_all(w.state());
    let plots = w.detach_inherited_plots(site);
    let center = w.board().district(PlotId::new(78));
    let (districts, buildings) = w.set_city_replacement_center(site, center);
    check_all(w.state());
    w.restore_city_replacement_territory(site, districts, buildings);
    w.restore_inherited_plots(site, plots);
    w.reset_city_after_transfer(site, 25);
    check_all(w.state());
}
