//! Permanent eligibility and order-specific unit production requirements.
use super::{
    CompiledRules, Domain, GameState, OrderCheck, ProductionItem, UnitKind, can_train_formation,
    stockpile,
};

/// Permanent training exclusions, shared with lookahead. Temporary resource,
/// prerequisite and placement checks belong to the actual production order.
pub fn trainable_unit_type(
    rules: &CompiledRules,
    player: &crate::state::Player,
    kind: UnitKind,
) -> bool {
    let Some(def) = rules.units.get(kind.index()) else {
        return false;
    };
    def.trainable()
        && player.unit_replacement(rules,kind)==kind
        // CivilizationLevels.CanFoundCities controls training only. Starting
        // settlers can found normally and scripted grants bypass this gate.
        && (!(def.flags.major_civ_only || def.flags.can_found_city)
            || player.kind == crate::state::PlayerKind::Major)
        && (!def.flags.unique || player.unique_units.contains(kind.index()))
}

pub(super) fn check(
    state: &GameState,
    city: &crate::state::City,
    player: &crate::state::Player,
    item: ProductionItem,
    check: OrderCheck,
    has_building: impl Fn(c6_core::BuildingKind) -> bool,
) -> Result<(), &'static str> {
    let rules = state.rules();
    let city_id = city.id;
    let kind = item.unit().ok_or("not a unit order")?;
    let def = rules.unit(kind);
    if let ProductionItem::Formation { rank, .. } = item
        && !can_train_formation(state, city, kind, rank)
    {
        return Err("formation training unavailable");
    }
    if !trainable_unit_type(rules, player, kind)
        || def.prereq_building.is_some_and(|b| !has_building(b))
        || !crate::progression::archaeology::can_train(state, city, kind)
        || (def.flags.can_found_city && crate::lifecycle::settlement_disabled(state, city.owner))
    {
        return Err("unit cannot be trained via production");
    }
    if let Some(t) = def.prereq_tech
        && !player.has_tech(t)
    {
        return Err("missing prerequisite technology");
    }
    if let Some(c) = def.prereq_civic
        && !player.has_civic(c)
    {
        return Err("missing prerequisite civic");
    }
    if def.flags.is_trader && !crate::economy::trade::can_train(state, player, city_id, kind) {
        return Err("no available trade route slot");
    }
    if def.flags.spy {
        // The front order in another city reserves a slot. Rechecking our
        // own order must not count it twice. Captives and travelers still count.
        let training = player
            .cities
            .iter()
            .filter(|&&id| {
                id != city_id
                    && state
                        .cities()
                        .get(id)
                        .and_then(|c| c.active_order())
                        .is_some_and(|order| order.item.unit() == Some(kind))
            })
            .count();
        if training + player.espionage.occupied_slots() >= crate::espionage::capacity(state, player)
        {
            return Err("no available spy slot");
        }
    }
    if player.unit_obsolete(def)
        || crate::economy::successors::superseded(state, city, player, item)
    {
        return Err("unit is obsolete");
    }
    if city.population <= u16::from(def.population_cost)
        || (kind == UnitKind::SuleimanJanissary && city.population < 2)
    {
        return Err("city population too low");
    }
    if !stockpile::can_start(state, player, city, item, check) {
        return Err("insufficient strategic resource");
    }
    if def.domain == Domain::Air && !crate::combat::air::can_train_aircraft(state, city_id) {
        return Err("requires a free slot at an operational aerodrome");
    }
    if def.domain != Domain::Air && !training_site(state, city, def) {
        return Err("training district unavailable");
    }
    if def.domain == Domain::Sea && !crate::economy::placement::can_train_naval(state, city) {
        return Err("naval unit requires coastal city or harbor");
    }
    Ok(())
}

// BuildQueue::CanTrain combines pillage and contamination independently.
// Charged units can clean a contaminated training site, even if pillaged.
// Once cleaned, the district must be repaired for ordinary training.
pub(super) fn training_site(
    s: &GameState,
    c: &crate::state::City,
    unit: &c6_rules::UnitDef,
) -> bool {
    let r = s.rules();
    use c6_rules::DistrictRole;
    let center_pillaged = s
        .board()
        .district(c.plot)
        .and_then(|id| s.districts().get(id))
        .is_some_and(|d| d.pillaged);
    let center_contaminated = s.fallout(c.plot) > 0;
    let mut pillaged = center_pillaged;
    let mut contaminated = center_contaminated;
    if unit.is_combat() {
        let role = if unit.domain == Domain::Sea {
            DistrictRole::Harbor
        } else {
            DistrictRole::Encampment
        };
        if let Some(d) = c
            .districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .find(|d| d.completed && r.district(d.kind).role == role)
        {
            // With no matching district the center-only branch checks
            // damage and fallout. With two sites occupancy must affect both.
            let occupied = |plot| super::super::wonder_sites::occupied(s, c.owner, plot);
            if occupied(c.plot) && occupied(d.plot) {
                return false;
            }
            if unit.domain == Domain::Sea && !s.board().center_sea_access(c.plot) {
                pillaged = d.pillaged;
                contaminated = s.fallout(d.plot) > 0;
            } else {
                pillaged &= d.pillaged;
                contaminated &= s.fallout(d.plot) > 0;
            }
        }
    }
    if contaminated {
        unit.build_charges
    } else {
        !pillaged
    }
}
