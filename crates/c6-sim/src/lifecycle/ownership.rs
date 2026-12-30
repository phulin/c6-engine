//! City ownership changes shared by combat, liberation and loyalty rebellions.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::progression::government::{Layout, city_slots};
use crate::{
    diplomacy::{conquest, loyalty::Rebellion},
    economy, movement,
};
use c6_core::{CityId, PlayerId, PlotId};
use c6_rules::{CompiledRules, Domain};
use crate::state::{GameState, Player, PlayerKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureDisposition {
    Keep,
    Raze,
    Liberate,
    Reject,
    /// Liberate to the pre-occupation owner when different from the founder.
    LiberatePrevious,
}

// Older saves only tracked the immediate predecessor in PendingCapture.
fn predecessor(s: &GameState, city: &crate::state::City) -> PlayerId {
    city.owner_before_occupation
        .or_else(|| {
            s.pending_capture()
                .filter(|p| p.city == city.id)
                .map(|p| p.previous_owner)
        })
        .unwrap_or(city.owner)
}

/// Standard XP2 Rules::Players::CanRaze. During damage resolution the
/// alliances belong to the defending owner. After conquest they belong to
/// the new owner. The occupation predecessor can differ from the founder.
pub(crate) fn can_raze(s: &GameState, city: &crate::state::City, conqueror: PlayerId) -> bool {
    let previous = predecessor(s, city);
    let original = city.original_owner;
    let allied = |id| s.diplomacy().get(city.owner, id).alliance;
    original != conqueror
        && previous != conqueror
        && !(city.is_original_capital
            && s.players()
                .get(original)
                .is_some_and(|p| p.kind == PlayerKind::Major))
        && !allied(original)
        && !allied(previous)
}

pub(crate) fn reset_occupation(w: &mut WorldMut<'_>, former: PlayerId, occupier: Option<PlayerId>) {
    // Defeat cedes cities by surviving major, then that player's
    // local city slots. The grievance log preserves this dispatch order.
    let s = w.state();
    let cities = s
        .players()
        .iter()
        .filter(|(id, p)| match occupier {
            Some(owner) => *id == owner,
            None => p.alive && p.kind == PlayerKind::Major,
        })
        .flat_map(|(_, p)| p.cities_in_slot_order())
        .filter(|&id| {
            s.cities()
                .get(id)
                .is_some_and(|c| c.occupied && c.owner_before_occupation == Some(former))
        })
        .collect::<Vec<_>>();
    for id in cities {
        w.edit_city(id, |c| c.occupied = false);
        if occupier.is_none() {
            conquest::cede(w, id);
        }
    }
}

pub fn validate_disposition(
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    choice: CaptureDisposition,
) -> Result<(), &'static str> {
    let pending = state.pending_capture().ok_or("no capture pending")?;
    let c = state.cities().get(city).ok_or("unknown city")?;
    if city != pending.city || actor != c.owner {
        return Err("not your pending capture");
    }
    if c.identity.rebelled_from.is_some() {
        return match choice {
            CaptureDisposition::Keep => Ok(()),
            CaptureDisposition::Reject
                if state.players().slot_count() < 64
                    || state
                        .players()
                        .iter()
                        .any(|(_, p)| p.kind == PlayerKind::FreeCities) =>
            {
                Ok(())
            }
            _ => Err("cannot resolve cultural accession this way"),
        };
    }
    match choice {
        CaptureDisposition::Reject => Err("only a cultural accession can be rejected"),
        CaptureDisposition::Keep => Ok(()),
        CaptureDisposition::Raze => {
            if !can_raze(state, c, actor) {
                return Err("protected city");
            }
            Ok(())
        }
        CaptureDisposition::Liberate | CaptureDisposition::LiberatePrevious => {
            let recipient = if choice == CaptureDisposition::Liberate {
                c.original_owner
            } else {
                predecessor(state, c)
            };
            if recipient == actor
                || recipient == pending.previous_owner
                || (choice == CaptureDisposition::LiberatePrevious && recipient == c.original_owner)
                || !state
                    .players()
                    .get(recipient)
                    .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
                || state.is_at_war(actor, recipient)
            {
                return Err("cannot liberate to this player");
            }
            Ok(())
        }
    }
}

pub(crate) fn transfer(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    recipient: PlayerId,
    loyalty: i16,
) {
    let population = world.state().cities().get(city).unwrap().population;
    transfer_at_population(rules, world, city, recipient, loyalty, population);
}

pub(crate) fn transfer_at_population(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    recipient: PlayerId,
    loyalty: i16,
    population: u16,
) {
    crate::progression::ages::ownership::returned(rules, world, city, recipient);
    super::free_cities::disband(world, city);
    world.edit_city(city, |c| c.identity = Default::default());
    transfer_with_identity(rules, world, city, recipient, loyalty, population, false);
}

fn transfer_with_identity(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    recipient: PlayerId,
    loyalty: i16,
    population: u16,
    cultural: bool,
) {
    crate::progression::ages::ownership::transferred(rules, world, city, recipient);
    economy::borders::remove_duplicate_industries(rules, world, city, recipient);
    let old = world.state().cities().get(city).unwrap().owner;
    let lost_capital = world
        .state()
        .players()
        .get(old)
        .is_some_and(|p| p.capital == city);
    // Placement refreshes prices before the transferred sites are restored.
    economy::district_cost::refresh_all(rules, world, recipient);
    economy::wonder_construction::abandon(rules, world, city);
    let improvements = economy::borders::take_improvements(world, city);
    super::losing_city(rules, world, city);
    crate::combat::air::evacuate_city(
        rules,
        world,
        city,
        improvements.iter().filter_map(|site| site.airstrip(rules)),
    );
    crate::progression::great_people::transfer_wonders(rules, world, city, Some(recipient));
    let layouts = city_slots(rules, world.state(), city)
        .then(|| [old, recipient].map(|id| Layout::before(rules, world.state(), id)));
    let buildings = world.state().cities().get(city).unwrap().buildings;
    for i in buildings.iter_ones() {
        let tier = rules.buildings[i].government_tier;
        if tier > 0 {
            crate::progression::government::lose_legacy(rules, world, old, tier);
        }
    }
    economy::stockpile::remove_front(rules, world, city);
    let first_acquisition = !world.state().ever_had_city(recipient);
    let c = world.state().cities().get(city).unwrap();
    let center = c.plot;
    let faith = crate::progression::religion::benefits::Majority::of(c);
    let (initial, first) = super::placement_population(rules, world.state(), recipient, center);
    crate::diplomacy::agendas::districts::changed(rules, world, old);
    crate::diplomacy::neighbors::city_changed(world, old);
    crate::diplomacy::agendas::structure(rules, world, city);
    let guarantees = crate::diplomacy::loyalty::Guarantees::at_city(rules, world.state(), city);
    world.begin_city_replacement(city, recipient);
    crate::diplomacy::neighbors::city_changed(world, recipient);
    crate::progression::archaeology::district_completed(rules, world, recipient, center);
    // Placement signals the starting population before restoring structures.
    // Its transient pressure must not contaminate the copied religion.
    let mut faiths = Vec::new();
    world.edit_city(city, |c| {
        faiths = std::mem::take(&mut c.faiths);
        c.luxury_amenities = 0;
        c.park_amenities = 0;
        c.weariness_amenities = 0;
        c.wonder_amenities = 0;
        c.engineers = Default::default();
        c.first_city_at_founding = first;
        c.population = initial;
        c.citizen_focus = crate::state::CitizenFocus::Balanced;
        c.locked_plots.clear();
        c.worked_plots.clear();
    });
    crate::progression::boosts::population(rules, world, city);
    world.report_city_population(city);
    super::victory::city_acquired(world);
    movement::placement::lost_trade_center(rules, world, old, center);
    // Placement annexes the ring before it validates the center. Outer
    // purchases and old districts are still absent during both checks.
    world.rebuild_territory(city, |w| {
        // Placement assigns the starting citizens with just the center,
        // before SetPurchasedPlots restores the old borders and structures.
        let district = w.state().board().district(center);
        let mut districts = district.into_iter().collect();
        w.edit_city(city, |c| {
            std::mem::swap(&mut c.districts, &mut districts);
            c.buildings = Default::default();
        });
        crate::diplomacy::agendas::districts::changed(rules, w, recipient);
        // As on founding, the replacement center connects its deposit
        // before the first citizen creates amenity demand. Preserve the
        // resulting grants until another resource event redistributes them.
        if w.state().board().resource(center).is_some_and(|k| {
            matches!(
                rules.resource(k).class,
                c6_rules::ResourceClass::Luxury | c6_rules::ResourceClass::Bonus
            )
        }) {
            w.edit_city(city, |c| c.population = 0);
            economy::site_supply_changed(rules, w, center);
            w.edit_city(city, |c| c.population = initial);
        }
        economy::borders::founding(rules, w, city);
        economy::reassign_citizens(rules, w, city);
        w.edit_city(city, |c| {
            c.districts = districts;
            c.buildings = buildings;
        });
        movement::borders::center(rules, w, center);
    });
    let acquired_slots = layouts.map(|[lost, gained]| {
        lost.rebuild(rules, world);
        gained
    });
    for wonder in &rules.wonders {
        if wonder.grants_promotion.is_some() && world.state().wonder_city(wonder.kind) == Some(city)
        {
            crate::progression::choices::wonder_acquired(rules, world, city, wonder.kind);
        }
    }

    world.edit_city(city, |c| {
        c.loyalty = loyalty;
        // Growth, Trade and CulturalIdentity are new components. Permanent
        // Great Person grants affected the old instances. The construction
        // signal also skips RunOnce modifiers, including Huey's lake count.
        // Medici's extra slots instead belong to the copied Buildings data.
        c.incoming_trade_bonuses = 0;
        c.military_loyalty = 0;
        // XP2 reconstructs Growth, Culture, Citizens and BuildQueue on
        // transfer. The territory and surviving buildings are restored
        // separately, without the former owner's progress or assignments.
        c.siphoned_gold = 0;
        c.food_stored = 0;
        c.food_fraction = 0;
        c.growth_rounding_q8 = 0;
        c.industry_rounding = Default::default();
        c.growth_notices = Default::default();
        c.culture_stored = 0;
        c.culture_fraction = 0;
        c.culture_border_count = 0;
        c.next_culture_plot = None;
        // The old city object is destroyed on transfer. Its nonpermanent
        // project modifiers disappear, including terrestrial power demand.
        c.orbital_speed = 0;
        c.construction_rounding = Default::default();
        c.project_rounding = Default::default();
        c.terrestrial_lasers = 0;
        c.ever_generated_power = false;
        c.last_power_notice = 0;
        c.project_yields_q8 = [0; 4];
        c.used_project_charge = false;
        c.strikes_remaining = 0;
        c.power_supplied = 0;
        c.free_power_at_dispatch = 0;
        c.queue.clear();
        c.previous_production = None;
        c.suspended.clear();
        c.zoning.clear();
        c.building_plots
            .retain(|(k, _)| c.buildings.contains(k.index()));
        c.overflow_fraction = 0;
        c.production_overflow = 0;
        c.production_salvage = 0;
    });
    super::structures::transfer(rules, world, city, old, lost_capital);

    // Rebuilding a damaged wonder briefly attaches the recipient's
    // effects before replaying pillage on the new BuildQueue.
    if let Some(kind) = rules.suzerainty_wonder
        && world.state().wonder_city(kind) == Some(city)
        && world.state().board().wonder_pillaged(kind)
    {
        economy::envoys::retract_wonder(world, recipient, city);
    }
    // Construction replays the wonder's slot grant after CopyBuildings.
    // Clearing the recipient's cards now can leave signed building changes.
    if let Some(layout) = acquired_slots {
        layout.rebuild(rules, world);
    }
    // City::Manager rebuilds population from the recipient's starting
    // settlement size, even for peaceful transfers retaining every citizen.
    if population != initial {
        world.edit_city(city, |c| c.population = population);
    }
    // ChangePopulation also tries to employ idle citizens on a zero
    // delta. Existing jobs survive and improvements come back later,
    // without the reassignment triggered by a Builder's operation.
    economy::citizens::population_changed(rules, world, city, initial);
    crate::progression::ages::settlement::growth(rules, world, city, initial);
    crate::progression::boosts::population(rules, world, city);
    world.report_city_population(city);
    guarantees.resolve(rules, world);
    crate::diplomacy::loyalty::refresh_trend(rules, world, city);
    // CulturalIdentity runs with restored districts but no improvements.
    // The additional deal-item sweep occurs after Transfer returns.
    if cultural {
        movement::borders::transferred(rules, world, city, true);
    }
    movement::borders::transfer_center(rules, world, center);
    for site in improvements {
        site.restore(rules, world, true);
    }
    world.edit_city(city, |c| c.faiths = faiths);
    faith.changed(rules, world, city);
    // Power is rebuilt from surviving consumers and live sources. The new
    // city can signal first power even before the next fuel dispatch.
    world.edit_city(city, |c| c.refresh_power_demand(rules));
    economy::power::free_source_changed(rules, world, city);
    economy::defenses::acquired(rules, world, city, old);
    // A liberation or raze can follow immediately. Publish the transfer's
    // intermediate supply even if the final counts will match the opening.
    economy::refresh_supply(rules, world, old);
    economy::refresh_supply(rules, world, recipient);
    if first_acquisition {
        crate::progression::religion::grant_pantheon_unit(rules, world, recipient);
    }
    crate::traits::acquired(rules, world, recipient, city);
}

pub(crate) fn resolve(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    choice: CaptureDisposition,
) {
    let actor = world.state().active_player();
    let identity = &world.state().cities().get(city).unwrap().identity;
    match choice {
        CaptureDisposition::Reject => {
            if let Some(free) = free_player(rules, world) {
                world.edit_city(city, |c| {
                    c.identity.rejected.insert(actor.index());
                    c.identity.accumulated.retain(|&(id, _)| id != actor);
                });
                // Rejection transfers by gift, so it only expels from the center.
                change_allegiance(rules, world, city, free, false);
            }
        }
        // Keeping a gift or accession never imposes occupation or
        // triggers capture grievances.
        CaptureDisposition::Keep
            if identity.rebelled_from.is_some() || identity.gifted_from.is_some() =>
        {
            if identity.rebelled_from.is_some() {
                crate::progression::ages::ownership::returned(rules, world, city, actor);
                crate::progression::ages::record_with_rules(
                    rules,
                    world,
                    actor,
                    crate::progression::ages::Moment::AccessionKept,
                );
            }
            world.edit_city(city, |c| {
                // A kept accession ends this period of independence. Both
                // the totals and refusals belong to the old identity list.
                if c.identity.rebelled_from.take().is_some() {
                    c.identity.accumulated.clear();
                    c.identity.rejected = Default::default();
                }
                c.identity.gifted_from = None;
            })
        }
        CaptureDisposition::Keep => {
            let s = world.state();
            if let Some(c) = s.cities().get(city) {
                let previous = predecessor(s, c);
                let claim = s.players().get(previous).is_some_and(|p| {
                    super::survives(rules, s, p) && p.kind != PlayerKind::FreeCities
                });
                let occupied = claim && s.is_at_war(c.owner, previous);
                if claim {
                    world.set_occupation_claim(actor, previous, true);
                } else {
                    crate::diplomacy::congress::emergency::hostile::last_occupied(
                        world, city, previous,
                    );
                }
                conquest::capture(rules, world, city, previous, false);
                world.edit_city(city, |c| {
                    c.owner_before_occupation = Some(previous);
                    c.occupied = occupied;
                });
                movement::borders::enforce(rules, world, actor);
            }
        }
        CaptureDisposition::Raze => {
            let previous = predecessor(world.state(), world.state().cities().get(city).unwrap());
            crate::diplomacy::opinion::incident(
                world,
                previous,
                actor,
                c6_rules::modifier::opinion::Opinion::RazedCity,
            );
            gossip::notify(world, Gossip::Razed, actor, Some(previous));
            conquest::capture(rules, world, city, previous, true);
            super::losing_city(rules, world, city);
            crate::combat::air::evacuate_razed_city(rules, world, city);
            crate::progression::great_people::transfer_wonders(rules, world, city, None);
            let layout = city_slots(rules, world.state(), city)
                .then(|| Layout::before(rules, world.state(), actor));
            economy::stockpile::remove_front(rules, world, city);
            remove(rules, world, city);
            if let Some(layout) = layout {
                layout.rebuild(rules, world);
            }
        }
        CaptureDisposition::Liberate | CaptureDisposition::LiberatePrevious => {
            let c = world.state().cities().get(city).unwrap();
            let recipient = if choice == CaptureDisposition::Liberate {
                c.original_owner
            } else {
                predecessor(world.state(), c)
            };
            transfer(rules, world, city, recipient, 100);
            movement::borders::liberated(rules, world, city, actor);
            world.edit_city(city, |c| {
                // BY_LIBERATION applies capture damage, even when the
                // disposition came from a gift with an intact garrison.
                c.hp = c.max_hp - c.max_hp / 2;
                c.identity.liberator = Some(actor);
                c.owner_before_occupation = Some(recipient);
            });
            if !world.state().players().get(recipient).unwrap().alive {
                world.revive(recipient);
                crate::diplomacy::neighbors::revived(world, recipient);
                crate::diplomacy::agendas::refresh_advocates(world, recipient);
                crate::diplomacy::opinion::religious_contact_changed(world, recipient);
                if let Some(palace) = rules.buildings.iter().find(|b| b.palace) {
                    economy::create_building(rules, world, city, palace.kind);
                }
            }
            crate::progression::boosts::met(rules, world, actor, recipient);
            crate::diplomacy::opinion::incident(
                world,
                recipient,
                actor,
                c6_rules::modifier::opinion::Opinion::LiberatedCity,
            );
            gossip::notify(world, Gossip::Liberated(city), actor, Some(recipient));
            conquest::liberate(rules, world, city, actor);
        }
    }
    if choice == CaptureDisposition::Keep {
        crate::diplomacy::loyalty::refresh_trend(rules, world, city);
    }
    world.set_pending_capture(None);
    queue_accession(world, actor);
}

/// Cities::Destroy clears the center before displacing ships. Transfers
/// recreate the city in place and never run this step.
pub(crate) fn remove(rules: &CompiledRules, world: &mut WorldMut<'_>, city: CityId) {
    // Cities::Destroy dispatches before unlinking the delayed-death city.
    if let Some(c) = world.state().cities().get(city) {
        let owner = c.owner;
        // DestroyAll signals the center before the district is unlinked.
        crate::diplomacy::agendas::structure(rules, world, city);
        crate::diplomacy::agendas::districts::changed(rules, world, owner);
        crate::diplomacy::neighbors::city_changed(world, owner);
    }
    let guarantees = crate::diplomacy::loyalty::Guarantees::at_city(rules, world.state(), city);
    let Some(lost) = world.remove_city(city) else {
        return;
    };
    guarantees.resolve(rules, world);
    economy::refresh_supply(rules, world, lost.owner);
    movement::placement::lost_trade_center(rules, world, lost.owner, lost.plot);
    let s = world.state();
    let mut ships: Vec<_> = s
        .units()
        .iter()
        .filter_map(|(id, u)| {
            let d = rules.unit(u.kind);
            (u.plot == lost.plot && d.on_primary_layer() && d.domain == Domain::Sea).then_some(id)
        })
        .collect();
    ships.sort_unstable_by_key(|&id| s.arrival_order(id));
    for id in ships {
        let s = world.state();
        let Some(ship) = s.units().get(id) else {
            continue;
        };
        // GetFriendlyUnitsOfTypeCount excludes enemies. Select once in
        // ring order, then validate placement without an alternate search.
        let open = |&p: &PlotId| {
            s.board().terrain(p).is_water()
                && !s.units().iter().any(|(_, u)| {
                    u.plot == p
                        && rules.unit(u.kind).on_primary_layer()
                        && movement::orders::friendly_slot(rules, s, ship, u)
                })
        };
        let destination = s
            .board()
            .geometry()
            .neighborhood(lost.plot, 1)
            .skip(1)
            .find(open);
        match destination {
            Some(to) if movement::placement::valid_at(rules, s, ship, to) => {
                let turns = movement::placement::fortification(rules, s, to);
                world.move_one(id, to);
                world.edit_unit(id, |u| u.fortified_turns = turns);
            }
            Some(_) => (),
            None => {
                super::destroy_unit(rules, world, id);
            }
        }
    }
}

/// Cultural transfers and gifts may arrive during another player's activation.
/// Present the decisions in city order when the recipient gets control.
pub(crate) fn queue_accession(world: &mut WorldMut<'_>, actor: PlayerId) {
    let state = world.state();
    if state.pending_capture().is_some() {
        return;
    }
    let Some(p) = state.players().get(actor) else {
        return;
    };
    let pending = p.cities_in_slot_order().find_map(|city| {
        let identity = &state.cities().get(city)?.identity;
        let previous_owner = identity.rebelled_from.or(identity.gifted_from)?;
        Some(crate::state::PendingCapture {
            city,
            previous_owner,
        })
    });
    if let Some(pending) = pending {
        world.set_pending_capture(Some(pending));
    }
}

/// Stock setup reserves this seat even without a city. A partial scenario
/// may instead supply its accumulated research at the first transfer.
pub(crate) fn free_player(rules: &CompiledRules, world: &mut WorldMut<'_>) -> Option<PlayerId> {
    let state = world.state();
    if let Some((id, _)) = state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::FreeCities)
    {
        return Some(id);
    }
    if state.players().slot_count() >= 64 {
        return None;
    }
    let free = world.add_player(Player::new(
        PlayerId::NONE,
        "Free Cities".into(),
        PlayerKind::FreeCities,
        state.board().plot_count(),
        rules.techs.len(),
        rules.civics.len(),
        rules.units.len(),
        rules.resources.len(),
        c6_core::GovernmentKind::NONE,
    ));
    crate::world::previous_research(rules, world, free);
    world.activate_free_city_research(free);
    crate::visibility::survey_world(rules, world, free);
    // InitializeAISystems establishes surprise wars only against majors.
    // SetAtWar also introduces the pair even without a visible unit.
    for i in 0..world.state().players().slot_count() {
        let other = PlayerId::new(i as u32);
        if world
            .state()
            .players()
            .get(other)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            world.set_met(free, other);
            world.begin_war(free, other, crate::state::diplomacy::WarCause::Surprise);
        }
    }
    Some(free)
}

fn change_allegiance(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    to: PlayerId,
    cultural: bool,
) {
    super::free_cities::disband(world, city);
    if world
        .state()
        .players()
        .get(to)
        .is_some_and(|p| p.kind == PlayerKind::FreeCities)
    {
        super::free_cities::establish(rules, world, city, to);
    }
    let population = world.state().cities().get(city).unwrap().population;
    transfer_with_identity(rules, world, city, to, 100, population, cultural);
}

pub(crate) fn rebel(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    target: Rebellion,
) -> Option<PlayerId> {
    let c = world.state().cities().get(city)?;
    let previous = c.owner;
    let occupied = c.owner_before_occupation.filter(|_| c.occupied);
    let recipient = match target {
        Rebellion::Free => free_player(rules, world)?,
        Rebellion::Join(player) => player,
    };
    change_allegiance(rules, world, city, recipient, true);
    if let Some(prior) = occupied {
        world.check_occupation_claim(previous, prior);
    }
    if matches!(target, Rebellion::Join(_)) {
        world.edit_city(city, |c| c.identity.rebelled_from = Some(previous));
    }
    Some(recipient)
}
