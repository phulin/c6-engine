//! City unit grants and deployment.
use super::*;

pub(crate) fn grant_formation(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
    rank: c6_rules::MilitaryFormation,
) -> Option<UnitId> {
    grant_at_origin(world, city_id, kind, None, rank)
}

/// GrantFreeUnitInCity uses the player replacement and a freshly evaluated
/// military spawn point for each unit in a batch.
pub(crate) fn grant_in_city(world: &mut WorldMut<'_>, city_id: CityId, kind: UnitKind) -> bool {
    let rules = world.rules();
    let Some(city) = world.state().cities().get(city_id) else {
        return false;
    };
    let owner = city.owner;
    let leader = world
        .state()
        .players()
        .get(owner)
        .and_then(|p| rules.leader(p.leader));
    grant_exact_in_city(world, city_id, leader.map_or(kind, |l| l.unit(kind)))
}

/// GrantFreeUnitInCity with AllowUniqueOverride disabled.
pub(crate) fn grant_exact_in_city(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
) -> bool {
    grant_formation(world, city_id, kind, c6_rules::MilitaryFormation::Single).is_some()
}

/// Player::Stats compares melee and ranged strength, preferring the later
/// collection entry on ties. Free units require the unlock, not stockpiles,
/// a city production prerequisite, or the absence of a successor.
pub(crate) fn grant_best_unit(
    w: &mut WorldMut<'_>,
    city: CityId,
    at: PlotId,
    accepts: impl Fn(&c6_rules::UnitDef) -> bool,
) -> Option<UnitId> {
    let owner = w.state().cities().get(city)?.owner;
    let kind = best_unit(w.state(), owner, accepts)?;
    grant_at_origin(w, city, kind, Some(at), c6_rules::MilitaryFormation::Single)
}

pub(crate) fn best_unit(
    s: &GameState,
    owner: PlayerId,
    accepts: impl Fn(&c6_rules::UnitDef) -> bool,
) -> Option<UnitKind> {
    let r = s.rules();
    let player = s.players().get(owner)?;
    r.units
        .iter()
        .filter(|u| {
            accepts(u) && player.has_unit_prerequisites(u) && trainable_unit_type(r, player, u.kind)
        })
        .max_by_key(|u| (u.melee.max(u.ranged), u.collection_index))
        .map(|u| u.kind)
}

pub(crate) fn grant_at_origin(
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
    origin: Option<PlotId>,
    rank: c6_rules::MilitaryFormation,
) -> Option<UnitId> {
    let rules = world.rules();
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
    };
    let (owner, city_plot) = (city.owner, city.plot);
    let def = rules.unit(kind);
    let promotion = world
        .state()
        .players()
        .get(owner)?
        .has_established_promotion(city_id, c6_rules::GovernorPromotion::Embrasure)
        || world
            .state()
            .ally_at_level(owner, c6_rules::Alliance::Military, 3)
            .is_some();
    if def.flags.spy {
        let mut agent = crate::state::espionage::Spy {
            // A harvest can complete training after RestoreMovement.
            moves_spent: world.runtime().is_live()
                && !world.runtime().closing_orders
                && world.state().active_player() == owner
                && world
                    .state()
                    .players()
                    .get(owner)?
                    .computer_difficulty()
                    .is_some(),
            station: Some(crate::state::espionage::Station {
                city: city_id,
                owner,
                assignment: None,
            }),
            ..Default::default()
        };
        agent.citizen = crate::diplomacy::intelligence::citizen(world, owner, false);
        let mut ctx = Evaluation::for_player(world.state(), owner);
        ctx.target = Some(kind);
        if promotion || ctx.has_flag(c6_rules::RuleFlag::FreePromotion) {
            agent.choices = crate::progression::choices::spy(world, owner, kind);
        }
        world.recruit_spy(owner, agent);
        record_training(world, owner, kind);
        return None;
    }
    let base = if def.domain == Domain::Air {
        let Some(base) = crate::combat::air::production_base(world.state(), city_id) else {
            return None;
        };
        Some(base)
    } else {
        None
    };
    // Placement::Set with validation flags zero does not search for an
    // empty friendly slot. A completed order may temporarily stack at its
    // selected origin. This alone does not force displacement.
    let spawn_plot = match base {
        Some((_, plot)) => plot,
        None => super::super::placement::unit_origin(
            world.state(),
            city,
            def,
            origin.unwrap_or(city_plot),
        ),
    };
    let extra_charges = if def.flags.can_improve {
        let ctx = Evaluation::for_city(world.state(), city_id);
        super::trained_builder_bonus(&ctx).max(0) as u8
    } else if def.flags.engineer {
        let mut ctx = Evaluation::for_city(world.state(), city_id);
        ctx.target = Some(kind);
        ctx.sum_i32(TargetKind::City, Channel::BuilderCharges)
            .max(0) as u8
    } else {
        spread_bonus(world.state(), city, def)
    };
    let max_mp = crate::movement::initial_movement(world.state(), owner, def);
    let unit_religion = if def.tracks_religion() {
        let p = world.state().players().get(owner)?;
        Some(
            city.majority_religion()
                .or(p.religion)
                .or_else(|| crate::progression::culture::majority_religion(world.state(), p))?,
        )
    } else {
        None
    };
    let recruit = Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot: spawn_plot,
        hp: Unit::MAX_HP,
        // AI::Control::OnUnitCreated spends a village recruit's moves
        // only during an active AI turn. A foreign loyalty flip can grant
        // Spain a Builder outside its activation (Windows 69, turn 433).
        movement: if world.runtime().closing_orders
            || world.state().active_player() != owner
            || (world.runtime().applying_goody.contains(owner.index())
                && world
                    .state()
                    .players()
                    .get(owner)?
                    .human_difficulty
                    .is_some())
        {
            max_mp
        } else {
            c6_core::MovementPoints::ZERO
        },
        movement_start: max_mp,
        has_moved: false,
        moved_into_zoc: false,
        attacks_remaining: crate::combat::BASE_ATTACKS,
        charges: def.charges.saturating_add(extra_charges),
        xp: 0,
        level: 0,
        promotions: Default::default(),
        last_trade_partner: c6_core::PlayerId::NONE,
        promotion_choices: None,
        formation: c6_rules::MilitaryFormation::Single,
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        orders: UnitOrders::IDLE,
        acted_this_turn: false,
        eligible_to_heal: false,
        religion: unit_religion,
    };
    // Units::Create dispatches OnUnitCreated before Placement::Set.
    // A training quest can redistribute luxuries before Retainers sees
    // the new garrison.
    let unit = world.spawn_unplaced(recruit);
    let mut training = c6_rules::training::TrainingFlags::default();
    if let Some(c) = world.state().cities().get(city_id) {
        if let Some(player) = world.state().players().get(owner)
            && player.leader == Some(c6_rules::Leader::Lautaro)
            && player
                .governor_at(city_id)
                .is_some_and(|g| player.is_established(g))
        {
            use c6_rules::training::Training;
            training.train(
                if c.original_owner == owner {
                    Training::Toqui
                } else {
                    Training::ToquiConquered
                },
                def,
            );
        }
        for &id in &c.districts {
            if let Some(d) = world.state().districts().get(id)
                && d.completed
                && !d.pillaged
                && let Some(t) = rules.district(d.kind).training
            {
                training.train(t, def);
            }
        }
        for i in c.buildings.iter_ones() {
            let b = &rules.buildings[i];
            if let Some(t) = b.training
                && c.has_operating_building(b.kind)
            {
                training.train(t, def);
            }
        }
    }
    if training != Default::default() {
        world.merge_unit_training(unit, training);
    }
    crate::progression::unit_created(world, unit);
    world.place_recruit(unit, spawn_plot, false);
    crate::combat::formations::set_rank(world, unit, rank);
    crate::progression::archaeology::assign(world, city_id, kind, unit);
    crate::movement::placement::finish_placement(world, unit);
    if promotion {
        crate::progression::experience::promote(world, unit);
    }
    if def.melee > 0 {
        world.observe_armies(owner, &[unit], false);
    }
    if def.tracks_religion()
        && let extra = religious_promotions(world.state(), owner, city_id)
        && extra > 0
    {
        world.set_unit_stored_promotions(
            unit,
            world
                .state()
                .unit_grants(unit)
                .stored_promotions
                .saturating_add(extra),
        );
    }
    if matches!(
        def.promotion_class,
        c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
    ) {
        if def.promotion_class == c6_rules::UnitClass::Apostle {
            crate::progression::choices::new_unit(world, unit);
        }
        crate::progression::choices::offer(world, unit);
    }
    if let Some((base, _)) = base {
        world.base_aircraft(unit, base);
    }
    // UnitConstructed runs after initialization for each copy, including
    // free city grants and the second ship from naval production.
    crate::combat::history::trained(world, unit);
    record_training(world, owner, kind);
    Some(unit)
}

/// District completion picks an origin using the existing unit's placement,
/// including its own plot. This is distinct from a queued civilian purchase.
pub(crate) fn grant_founding(w: &mut WorldMut<'_>, city: CityId, kind: UnitKind) {
    let r = w.rules();
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let p = s.players().get(owner).unwrap();
    let kind = r.leader(p.leader).map_or(kind, |l| l.unit(kind));
    let def = r.unit(kind);
    let at = s
        .units()
        .iter()
        .filter(|(_, unit)| {
            let other = r.unit(unit.kind);
            unit.plot == c.plot
                && other.layer_mask() == def.layer_mask()
                && other.formation == def.formation
        })
        .min_by_key(|(id, _)| s.arrival_order(*id))
        .and_then(|(_, unit)| crate::movement::placement::founding_origin(w, unit))
        .unwrap_or(c.plot);
    grant_at_origin(w, city, kind, Some(at), c6_rules::MilitaryFormation::Single);
}

/// The meteor modifier grants a unit of the best available promotion
/// class in the selected city. This bypasses temporary resource shortages
/// and production costs, and attaches the fuel exemption to the new ID.
pub(crate) fn grant_meteor_unit(world: &mut WorldMut<'_>, city_id: CityId) {
    let rules = world.rules();
    let s = world.state();
    let Some(city) = s.cities().get(city_id) else {
        return;
    };
    let Some(owner) = s.players().get(city.owner) else {
        return;
    };
    let eligible = rules.units.iter().filter(|def| {
        def.promotion_class == c6_rules::UnitClass::HeavyCavalry
            && trainable_unit_type(rules, owner, def.kind)
    });
    let strength = |u: &c6_rules::UnitDef| u.melee.max(u.ranged);
    // First definition wins equal strengths. With no researched candidate
    // the effect explicitly falls back to the weakest ever-trainable one.
    let Some(def) = eligible
        .clone()
        .filter(|d| {
            d.prereq_tech.is_none_or(|k| owner.has_tech(k))
                && d.prereq_civic.is_none_or(|k| owner.has_civic(k))
        })
        .min_by_key(|d| std::cmp::Reverse(strength(d)))
        .or_else(|| eligible.min_by_key(|d| strength(d)))
    else {
        return;
    };
    if let Some(unit) = grant_formation(
        world,
        city_id,
        def.kind,
        c6_rules::MilitaryFormation::Single,
    ) {
        world.set_unit_ignore_resource_maintenance(unit, true);
    }
}

fn spread_bonus(s: &GameState, city: &crate::state::City, def: &c6_rules::UnitDef) -> u8 {
    if !def.flags.can_spread_religion && !def.flags.requires_inquisition {
        return 0;
    }
    let mut ctx = Evaluation::for_city(s, city.id);
    ctx.target = Some(def.kind);
    [TargetKind::Player, TargetKind::City]
        .into_iter()
        .map(|target| ctx.sum_i32(target, Channel::SpreadCharges))
        .sum::<i32>()
        .max(0) as u8
}

fn religious_promotions(s: &GameState, owner: PlayerId, city: CityId) -> u8 {
    let active = s.players().get(owner).is_some_and(|p| {
        p.has_established_promotion(city, c6_rules::GovernorPromotion::PatronSaint)
    });
    s.cities()
        .get(city)
        .unwrap()
        .inherited_religion
        .promotions
        .saturating_add(u8::from(active))
}

/// Deterministic results of a religious unit purchase. A random proposal
/// is generated only when the order executes, never while quoting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReligiousPurchase {
    pub faith_hundredths: i64,
    pub affordable: bool,
    pub plot: PlotId,
    pub religion: c6_core::ReligionId,
    /// Spread charges, or healing charges for a Guru.
    pub charges: u8,
    pub granted: c6_core::BitMask192,
    /// Choices earned at creation, including the one stored by Patron Saint.
    pub promotions: u8,
    /// Applies to the initial offer. A later offer checks patronage again.
    pub unlimited_choices: bool,
}

pub fn religious_purchase(
    s: &GameState,
    actor: PlayerId,
    city: CityId,
    kind: UnitKind,
) -> Option<ReligiousPurchase> {
    let r = s.rules();
    use crate::progression::choices;
    let c = s.cities().get(city)?;
    let p = s.players().get(actor)?;
    let def = r.units.get(kind.index())?;
    if c.owner != actor || def.religious_strength == 0 {
        return None;
    }
    let faith_hundredths = faith_purchase_cost_hundredths(s, city, kind).ok()?;
    let apostle = def.promotion_class == c6_rules::UnitClass::Apostle;
    let mut granted = c6_core::BitMask192::default();
    if apostle {
        for id in choices::wonder_promotions(s, actor) {
            if choices::eligible(r, def.promotion_class, &granted, id) {
                granted.insert(id.index());
            }
        }
    }
    Some(ReligiousPurchase {
        faith_hundredths,
        affordable: p.faith >= faith_hundredths,
        plot: super::super::placement::unit_origin(s, c, def, c.plot),
        religion: c.majority_religion()?,
        charges: def.charges.saturating_add(spread_bonus(s, c, def)),
        granted,
        promotions: if apostle {
            religious_promotions(s, actor, city).saturating_add(1)
        } else {
            0
        },
        unlimited_choices: apostle && choices::unlimited(s, actor, kind),
    })
}
