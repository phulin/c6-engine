//! Concert offers, 3d6 outcome weights and one-time tourism.
use crate::{GameEvent, modifiers};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, ConcertEffect as Effect, UnitClass, Venue};
use c6_state::{GameState, PlayerKind, Unit, WorldMut};

#[derive(Clone, Copy, Debug)]
pub struct Concert {
    unit: UnitId,
    owner: PlayerId,
    target: PlayerId,
    city: CityId,
    plot: PlotId,
    sales: i32,
    pub base_tourism: i32,
    /// Counts of 3d6 outcomes in descending order of stars.
    pub weights: [u32; 6],
}

fn weights(level: i32) -> [u32; 6] {
    const DICE: [u32; 19] = [
        0, 0, 0, 1, 3, 6, 10, 15, 21, 25, 27, 27, 25, 21, 15, 10, 6, 3, 1,
    ];
    let mut high = 19;
    std::array::from_fn(|i| {
        let low = (17 - 2 * i as i32 - (level - 1)).clamp(8 - i as i32, high - 1);
        let n = DICE[low as usize..high as usize].iter().sum();
        high = low;
        n
    })
}

fn effects<'a>(r: &'a CompiledRules, u: &'a Unit) -> impl Iterator<Item = Effect> + 'a {
    r.promotions
        .iter()
        .filter_map(|p| p.concert.filter(|_| u.has_promotion(p.kind)))
}

pub(crate) fn can_name(r: &CompiledRules, s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    s.units()
        .get(id)
        .is_some_and(|u| u.owner == actor && r.unit(u.kind).promotion_class == UnitClass::RockBand)
        && s.players()
            .get(actor)
            .is_some_and(|p| !p.tourism.bands.iter().any(|band| band.unit == id))
}

pub fn prepare(r: &CompiledRules, s: &GameState, actor: PlayerId, id: UnitId) -> Option<Concert> {
    let u = s.units().get(id)?;
    let b = s.board();
    let plot = u.plot;
    let target = b.owner(plot)?;
    if u.owner != actor
        || u.movement.is_zero()
        || r.unit(u.kind).promotion_class != UnitClass::RockBand
        || target == actor
        || s.players().get(target)?.kind != PlayerKind::Major
        || s.city_at_plot(plot).is_some()
        || !(b.is_passable_land(plot) || b.is_navigable_water(plot))
    {
        return None;
    }
    let band = s
        .players()
        .get(actor)?
        .tourism
        .bands
        .iter()
        .find(|band| band.unit == id)?;
    if band.played.contains(&plot) {
        return None;
    }
    let city = b.city_owner(plot)?;
    let c = s.cities().get(city)?;
    let district = b.district(plot).and_then(|id| s.districts().get(id));
    let mut base = 0;
    let mut valid = false;
    let mut venues = [None; 5];
    if let Some(d) = district.filter(|d| d.completed) {
        let def = r.district(d.kind);
        venues[0] = def.venue;
        for i in c.buildings.iter_ones() {
            let building = &r.buildings[i];
            if building.district == d.kind || Some(building.district) == def.replaces {
                base += building.concert_tourism;
                valid |= building.concert_tourism > 0 && !c.pillaged_buildings.contains(i);
            }
        }
    }
    if b.wonder(plot).is_some() && district.is_none_or(|d| !d.pillaged) {
        venues[1] = Some(Venue::Wonder);
        base += 1000;
        valid = true;
    }
    if s.in_park(plot) {
        venues[2] = Some(Venue::Park);
    }
    if b.natural_wonder(plot).is_some() {
        venues[3] = Some(Venue::NaturalWonder);
    }
    if b.improvement(plot)
        .is_some_and(|k| r.improvement(k).seaside_resort)
        && !b.is_improvement_pillaged(plot)
    {
        venues[4] = Some(Venue::Resort);
    }
    let mut level = band.level;
    for effect in effects(r, u) {
        if let Effect::Venue(allowed, bonus, amount) = effect {
            for &venue in venues.iter().flatten() {
                if allowed.contains(&Some(venue)) {
                    level += bonus;
                    base += amount;
                    valid |= amount > 0
                        && (venues[0] != Some(venue) || district.is_some_and(|d| !d.pillaged));
                }
            }
        }
    }
    valid.then_some(Concert {
        unit: id,
        owner: actor,
        target,
        city,
        plot,
        sales: band.sales,
        base_tourism: base,
        weights: weights(level),
    })
}

pub(crate) fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, plan: Concert) -> GameEvent {
    let Concert {
        unit,
        owner,
        target,
        city,
        plot,
        sales,
        base_tourism,
        weights,
    } = plan;
    let mut roll = w.gameplay_rng().below(weights.iter().sum());
    let mut index = 0;
    while roll >= weights[index] {
        roll -= weights[index];
        index += 1;
    }
    let mut tourism = (100 + sales + [200, 0, 150, -25, 100, -25][index]) * base_tourism / 100;
    let u = *w.state().units().get(unit).expect("validated concert");
    let s = w.state();
    if !s
        .players()
        .iter()
        .any(|(id, p)| p.alive && p.kind == PlayerKind::Major && s.is_at_war(target, id))
    {
        tourism =
            tourism * (100 + modifiers::unit_bonus(r, s, &u, Channel::PeaceConcertPercent)) / 100;
    }
    super::culture::credit(w, owner, target, i64::from(tourism) * 256);
    let retired = index >= 4;
    if let Some(mut p) = w.player_mut(owner)
        && let Some(b) = p.tourism.bands.iter_mut().find(|b| b.unit == unit)
    {
        b.sales += [200, 150, 100, 50, 0, 0][index];
        b.played.push(plot);
        if index < 2 {
            b.level = (b.level + 1).min(4);
        }
    }
    if index < 2 && u.level < 3 {
        super::choices::offer(r, w, unit);
    }
    for effect in effects(r, &u) {
        match effect {
            Effect::Venue(..) => {}
            Effect::Share { range, percent } => {
                for i in 0..w.state().players().slot_count() {
                    let id = PlayerId::new(i as u32);
                    let s = w.state();
                    if id != owner
                        && id != target
                        && s.players().get(id).is_some_and(|p| {
                            p.alive
                                && p.kind == PlayerKind::Major
                                && p.cities
                                    .iter()
                                    .filter_map(|&id| s.cities().get(id))
                                    .any(|c| s.board().geometry().distance(plot, c.plot) <= range)
                        })
                    {
                        super::culture::credit(
                            w,
                            owner,
                            id,
                            i64::from(tourism * percent / 100) * 256,
                        );
                    }
                }
            }
            Effect::Loyalty(n) => w.edit_city(city, |c| c.set_loyalty_q8(c.loyalty_q8() + 256 * n)),
            Effect::Gold(pct) => {
                if let Some(mut p) = w.player_mut(owner) {
                    p.gold += i64::from(tourism * pct / 100) * 100;
                }
            }
            Effect::Convert => {
                if let Some(rel) = w.state().players().get(owner).and_then(|p| p.religion) {
                    w.edit_city(city, |c| {
                        if c.majority_religion() != Some(rel) && c.population > 0 {
                            let pop = i32::from(c.population);
                            let total: i32 = c.religion_pressure.iter().map(|v| v.1).sum();
                            let current = c
                                .religion_pressure
                                .iter()
                                .find(|v| v.0 == rel)
                                .map_or(0, |v| v.1);
                            c.add_religion_pressure(
                                rel,
                                total * ((pop + 1) / 2 * 2) / pop + 1 - current,
                            );
                        }
                    });
                }
            }
        }
    }
    if retired {
        w.remove_unit(unit);
    } else {
        w.edit_unit(unit, |u| {
            u.movement = MovementPoints::ZERO;
            u.acted_this_turn = true;
        });
    }
    GameEvent::ConcertPerformed {
        unit,
        plot,
        stars: 6 - index as u8,
        tourism,
        retired,
    }
}
