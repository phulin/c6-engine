//! Concert offers, 3d6 outcome weights and one-time tourism.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip;
use crate::state::{GameState, PlayerKind, Unit};
use crate::{GameEvent, modifiers};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::{Channel, CompiledRules, ConcertEffect as Effect, ConcertResult, UnitClass, Venue};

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
        retirement_percent(self.weights)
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

fn retirement_percent(weights: [u32; 6]) -> u32 {
    let survival: u32 = ConcertResult::STOCK
        .iter()
        .zip(weights)
        .filter_map(|(row, weight)| (!row.retires).then_some(weight))
        .sum();
    (100 * 256 - (survival * 256 / 216) * 100) / 256
}

/// TourismBomb::CanStart keeps these failures visible in the operation list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConcertRequirement {
    Name,
    DifferentOwner,
    NotPlayed,
    Location,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConcertStatus {
    pub base_tourism: i32,
    pub retirement_percent: u32,
    pub unmet: Option<ConcertRequirement>,
}

/// Evaluate a revealed destination even when the band is unnamed or has
/// already played here. Full placement failures exclude the operation.
pub fn status_at(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
) -> Option<ConcertStatus> {
    let u = s.units().get(id)?;
    if u.owner != actor
        || r.unit(u.kind).promotion_class != UnitClass::RockBand
        || !s.players().get(actor)?.discovered.contains(plot.index())
        || s.city_at_plot(plot).is_some()
        || !crate::movement::placement::valid_at(r, s, u, plot)
    {
        return None;
    }
    let band = named_band(r, s, actor, id).map(|(_, band)| band);
    let (base_tourism, level, valid) = details(r, s, u, band.map_or(1, |b| b.level), plot);
    Some(ConcertStatus {
        base_tourism,
        retirement_percent: retirement_percent(weights(level)),
        unmet: requirement(s, u, band, plot)
            .err()
            .or_else(|| (!valid).then_some(ConcertRequirement::Location)),
    })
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
        && s.unit_name(id).is_none()
}

pub fn prepare(r: &CompiledRules, s: &GameState, actor: PlayerId, id: UnitId) -> Option<Concert> {
    let (u, band) = named_band(r, s, actor, id)?;
    if u.movement.is_zero() {
        return None;
    }
    quote(r, s, u, band, u.plot)
}

/// Like activation_plots, this is a destination query. It neither commits
/// a move nor requires movement to remain on the current turn.
pub fn preview(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
) -> Option<Concert> {
    let (u, band) = named_band(r, s, actor, id)?;
    if !s.players().get(actor)?.discovered.contains(plot.index()) {
        return None;
    }
    quote(r, s, u, band, plot)
}

fn quote(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    band: &crate::state::works::Band,
    plot: PlotId,
) -> Option<Concert> {
    let actor = u.owner;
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
        unit: u.id,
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
) -> Option<(&'s Unit, &'s crate::state::works::Band)> {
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
        .find(|b| b.unit == id && !b.name.is_empty())?;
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

/// RockBand::GetActivationPlots uses IterateNeighbors for bounded queries.
/// Its ring order differs from the map index order of the unbounded list.
pub fn nearby_activation_plots<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    actor: PlayerId,
    id: UnitId,
    range: u16,
) -> impl Iterator<Item = PlotId> + 'a {
    named_band(r, s, actor, id)
        .into_iter()
        .flat_map(move |(u, band)| {
            let known = &s.players().get(actor).unwrap().discovered;
            s.board()
                .geometry()
                .neighborhood(u.plot, range)
                .filter(move |&p| known.contains(p.index()) && venue(r, s, u, band, p).is_some())
        })
}

fn venue(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    band: &crate::state::works::Band,
    plot: PlotId,
) -> Option<(CityId, PlayerId, i32, i32)> {
    let target = requirement(s, u, Some(band), plot).ok()?;
    if s.city_at_plot(plot).is_some() {
        return None;
    }
    let city = s.board().city_owner(plot)?;
    let (base, level, valid) = details(r, s, u, band.level, plot);
    // Policy expulsion can strand a band if no alternate plot is available.
    (valid && crate::movement::placement::valid_at(r, s, u, plot))
        .then_some((city, target, base, level))
}

fn requirement(
    s: &GameState,
    u: &Unit,
    band: Option<&crate::state::works::Band>,
    plot: PlotId,
) -> Result<PlayerId, ConcertRequirement> {
    let band = band.ok_or(ConcertRequirement::Name)?;
    let target = s
        .board()
        .owner(plot)
        .filter(|&id| {
            id != u.owner
                && s.players()
                    .get(id)
                    .is_some_and(|p| p.kind == PlayerKind::Major)
        })
        .ok_or(ConcertRequirement::DifferentOwner)?;
    if band.played.contains(&plot) {
        return Err(ConcertRequirement::NotPlayed);
    }
    Ok(target)
}

fn details(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    mut level: i32,
    plot: PlotId,
) -> (i32, i32, bool) {
    let b = s.board();
    let city = b.city_owner(plot).and_then(|id| s.cities().get(id));
    let district = b.district(plot).and_then(|id| s.districts().get(id));
    let mut base = 0;
    let mut valid = false;
    let mut venues = [None; 5];
    // Both venue validation and valuation query GetBuildingsAtLocation.
    // An unplaced building cannot pay on a matching district. A damaged
    // one still adds value if a different building qualifies the venue.
    if let Some(c) = city {
        for &(kind, site) in &c.building_plots {
            if site == plot && c.has_building(kind) {
                let value = r.building(kind).concert_tourism;
                base += value;
                valid |= value > 0 && !c.pillaged_buildings.contains(kind.index());
            }
        }
    }
    if let Some(d) = district {
        venues[0] = r.district(d.kind).venue;
    }
    // The internal Wonder district exists from placement. Completion
    // controls the award, while level modifiers read the district type.
    let complete = s.completed_wonder_at(plot).is_some();
    if complete || b.wonder_site(plot).is_some() {
        venues[1] = Some(Venue::Wonder);
    }
    if complete && district.is_none_or(|d| !d.pillaged) {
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
    {
        venues[4] = Some(Venue::Resort);
    }

    for effect in effects(r, u) {
        if let Effect::Venue(allowed, bonus, amount) = effect {
            for &venue in venues.iter().flatten() {
                if allowed.contains(&Some(venue)) {
                    level += bonus;
                    // CalculateLevel uses plot types even when a separate
                    // feature supplies access to a damaged venue.
                    if (venues[0] == Some(venue) && district.is_some_and(|d| !d.completed))
                        || (venue == Venue::Resort && b.is_improvement_pillaged(plot))
                    {
                        continue;
                    }
                    base += amount;
                    valid |= amount > 0
                        && (venues[0] != Some(venue) || district.is_some_and(|d| !d.pillaged));
                }
            }
        }
    }
    // CalculateLevel can still count a natural wonder without an owning city.
    if city.is_some() {
        (base, level, valid)
    } else {
        (0, level, false)
    }
}

pub(crate) fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, plan: Concert) -> GameEvent {
    let weights = plan.weights;
    let mut roll = w.gameplay_rng().below(weights.iter().sum());
    let mut index = 0;
    while roll >= weights[index] {
        roll -= weights[index];
        index += 1;
    }
    resolve(r, w, plan, ConcertResult::STOCK[index])
}

// Keep the recorded result independent of the random draw. Replay
// controls can verify the consequences without reconstructing a seed.
pub(crate) fn resolve(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    plan: Concert,
    result: ConcertResult,
) -> GameEvent {
    let Concert {
        unit,
        owner,
        target,
        city,
        plot,
        ..
    } = plan;
    let tourism = plan.award(result);
    let u = *w.state().units().get(unit).expect("validated concert");
    super::culture::credit(w, owner, target, i64::from(tourism) * 256);
    let retired = result.retires;
    // XP2 counts the initial unit level. An unspent promotion locks XP,
    // but only an actual level at the cap sets the promotion flag.
    let capped = u.level >= ConcertResult::MAX_PROMOTIONS - 1;
    if let Some(mut p) = w.player_mut(owner)
        && let Some(b) = p.tourism_mut().bands.iter_mut().find(|b| b.unit == unit)
    {
        b.sales += result.album_sales;
        b.played.push(plot);
        if result.advances {
            b.max_promotions |= capped;
            if b.level < ConcertResult::MAX_LEVEL {
                b.level += 1;
            } else {
                b.max_level = true;
            }
        }
    }
    if result.advances && !capped {
        super::choices::offer(r, w, unit);
    }
    // Post-show effects have their own sequence, independent of the
    // promotion collection order. Each has one stock source.
    let mut share = None;
    let mut convert = false;
    let mut gold = None;
    for effect in effects(r, &u) {
        match effect {
            Effect::Venue(..) => {}
            Effect::Loyalty(n) => {
                w.edit_city(city, |c| c.change_loyalty_q8(256 * n));
                crate::diplomacy::loyalty::refresh_trend(r, w, city);
            }
            Effect::Share { range, percent } => share = Some((range, percent)),
            Effect::Convert => convert = true,
            Effect::Gold(pct) => gold = Some(pct),
        }
    }
    if let Some((range, percent)) = share {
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
                super::culture::credit(w, owner, id, i64::from(tourism * percent / 100) * 256);
            }
        }
    }
    if convert {
        if let Some(rel) = w.state().players().get(owner).and_then(|p| p.religion) {
            super::religion::benefits::change(r, w, city, |c| {
                if c.majority_religion() != Some(rel) && c.population > 0 {
                    c.add_pressure_q8(rel, c.pressure_needed_q8(rel));
                }
            });
        }
    }
    if let Some(pct) = gold
        && let Some(mut p) = w.player_mut(owner)
    {
        *p.gold_mut() += i64::from(tourism * pct / 100) * 100;
    }
    gossip::concert(
        w,
        crate::state::intelligence::ConcertRecord {
            turn: w.state().turn(),
            host: target,
            performer: owner,
            city,
            name: w.state().unit_name(unit).expect("named band").to_owned(),
            stars: result.stars,
        },
    );
    crate::progression::ages::record_with_rules(
        r,
        w,
        owner,
        crate::progression::ages::Moment::Concert { unit: u.kind, plot },
    );
    if retired {
        // TourismBomb kills retiring bands before FinishMoves. Refresh
        // the remaining formation without spending the band's balance.
        crate::movement::change_escort(r, w, unit, None);
        w.delay_unit_death(unit);
    } else {
        crate::movement::finish_preserving_activity(w, unit);
    }
    GameEvent::ConcertPerformed {
        unit,
        plot,
        stars: result.stars,
        tourism,
        retired,
    }
}
