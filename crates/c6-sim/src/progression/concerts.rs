//! Concert offers, 3d6 outcome weights and one-time tourism.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::{GameEvent, modifiers};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, ConcertEffect as Effect, ConcertResult, UnitClass, Venue};
use c6_state::{GameState, PlayerKind, Unit, WorldMut};

#[derive(Clone, Copy, Debug)]
pub struct Concert {
    unit: UnitId,
    owner: PlayerId,
    target: PlayerId,
    city: CityId,
    plot: PlotId,
    pub sales: i32,
    pub effective_level: i32,
    peace_percent: i32,
    pub base_tourism: i32,
    /// Counts of 3d6 outcomes in descending order of stars.
    pub weights: [u32; 6],
}

impl Concert {
    /// The tooltip computes Q8 survival against all 216 possible rolls.
    /// The actual weighted draw excludes rolls below the last row.
    pub fn retirement_percent(&self) -> u32 {
        let survival: u32 = ConcertResult::STOCK
            .iter()
            .zip(self.weights)
            .filter_map(|(row, weight)| (!row.retires).then_some(weight))
            .sum();
        (100 * 256 - (survival * 256 / 216) * 100) / 256
    }

    /// One-time award in draw order, after album sales and Flower Power.
    pub fn tourism_by_result(&self) -> [i32; 6] {
        ConcertResult::STOCK.map(|row| self.award(row))
    }

    fn award(&self, row: ConcertResult) -> i32 {
        let amount = (100 + self.sales + row.tourism_percent) * self.base_tourism / 100;
        amount * (100 + self.peace_percent) / 100
    }
}

fn weights(level: i32) -> [u32; 6] {
    const DICE: [u32; 19] = [
        0, 0, 0, 1, 3, 6, 10, 15, 21, 25, 27, 27, 25, 21, 15, 10, 6, 3, 1,
    ];
    let mut high = 19;
    std::array::from_fn(|i| {
        let low = (ConcertResult::STOCK[i].threshold - (level - 1)).clamp(8 - i as i32, high - 1);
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
    let (u, band) = named_band(r, s, actor, id)?;
    if u.movement.is_zero() {
        return None;
    }
    let plot = u.plot;
    let (city, target, base, level) = venue(r, s, u, band, plot)?;
    let peace_percent = if s
        .players()
        .iter()
        .any(|(id, p)| p.alive && p.kind == PlayerKind::Major && s.is_at_war(target, id))
    {
        0
    } else {
        modifiers::unit_bonus(r, s, u, Channel::PeaceConcertPercent)
    };
    Some(Concert {
        unit: id,
        owner: actor,
        target,
        city,
        plot,
        peace_percent,
        sales: band.sales + i32::from(s.players().get(actor)?.competition_rewards.band_sales),
        base_tourism: base,
        effective_level: level,
        weights: weights(level),
    })
}

fn named_band<'s>(
    r: &CompiledRules,
    s: &'s GameState,
    actor: PlayerId,
    id: UnitId,
) -> Option<(&'s Unit, &'s c6_state::works::Band)> {
    let u = s.units().get(id)?;
    if u.owner != actor || r.unit(u.kind).promotion_class != UnitClass::RockBand {
        return None;
    }
    let band = s
        .players()
        .get(actor)?
        .tourism
        .bands
        .iter()
        .find(|b| b.unit == id)?;
    Some((u, band))
}

/// GetActivationPlots tests revealed plots even after the band finishes
/// its moves. It does not predict how many turns the trip would take.
pub fn activation_plots<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    actor: PlayerId,
    id: UnitId,
) -> impl Iterator<Item = PlotId> + 'a {
    named_band(r, s, actor, id)
        .into_iter()
        .flat_map(move |(u, band)| {
            s.players()
                .get(actor)
                .unwrap()
                .discovered
                .iter_ones()
                .map(|i| PlotId::new(i as u32))
                .filter(move |&p| venue(r, s, u, band, p).is_some())
        })
}

fn venue(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    band: &c6_state::works::Band,
    plot: PlotId,
) -> Option<(CityId, PlayerId, i32, i32)> {
    let b = s.board();
    let target = b.owner(plot)?;
    if target == u.owner
        || s.players().get(target)?.kind != PlayerKind::Major
        || s.city_at_plot(plot).is_some()
        || band.played.contains(&plot)
    {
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
            // A placed but unfinished building has no building bit. A
            // pillaged one still contributes if another venue qualifies.
            if c.building_plot(building.kind).map_or_else(
                || building.district == d.kind || Some(building.district) == def.replaces,
                |site| site == plot,
            ) {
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
    // Policy expulsion may strand a band when no alternate plot is
    // available. Check placement independently of the previous move.
    (valid && crate::movement::placement::valid_at(r, s, u, plot))
        .then_some((city, target, base, level))
}

pub(crate) fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, plan: Concert) -> GameEvent {
    let Concert {
        unit,
        owner,
        target,
        city,
        plot,
        weights,
        ..
    } = plan;
    let mut roll = w.gameplay_rng().below(weights.iter().sum());
    let mut index = 0;
    while roll >= weights[index] {
        roll -= weights[index];
        index += 1;
    }
    let result = ConcertResult::STOCK[index];
    let tourism = plan.award(result);
    let u = *w.state().units().get(unit).expect("validated concert");
    super::culture::credit(w, owner, target, i64::from(tourism) * 256);
    let retired = result.retires;
    if let Some(mut p) = w.player_mut(owner)
        && let Some(b) = p.tourism_mut().bands.iter_mut().find(|b| b.unit == unit)
    {
        b.sales += result.album_sales;
        b.played.push(plot);
        if result.advances {
            b.level = (b.level + 1).min(ConcertResult::MAX_LEVEL);
        }
    }
    if result.advances && u.level < ConcertResult::MAX_PROMOTIONS - 1 {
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
                    *p.gold_mut() += i64::from(tourism * pct / 100) * 100;
                }
            }
            Effect::Convert => {
                if let Some(rel) = w.state().players().get(owner).and_then(|p| p.religion) {
                    super::religion::benefits::change(r, w, city, |c| {
                        if c.majority_religion() != Some(rel) && c.population > 0 {
                            c.add_pressure_q8(rel, c.pressure_needed_q8(rel));
                        }
                    });
                }
            }
        }
    }
    gossip::notify(w, Gossip::Concert(city, result.stars), target, Some(owner));
    crate::progression::ages::record_with_rules(
        r,
        w,
        owner,
        crate::progression::ages::Moment::First(c6_state::MomentKey::TourismBomb),
    );
    if retired {
        w.remove_unit(unit);
    } else {
        w.edit_unit(unit, |u| {
            u.movement = MovementPoints::ZERO;
            // FinishMoves alone preserves healing eligibility.
        });
    }
    GameEvent::ConcertPerformed {
        unit,
        plot,
        stars: result.stars,
        tourism,
        retired,
    }
}
