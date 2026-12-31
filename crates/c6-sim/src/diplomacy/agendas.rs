//! Directed requirements for historical and random agendas. Contact, structure
//! changes and the Stats pass are separate signals in XP2.
use crate::WorldMut;
use crate::economy;
use crate::state::{GameState, PlayerKind, diplomacy::OpinionScore};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::modifier::opinion::AgendaLead::{self, High, Low};
use c6_rules::{
    Leader, RandomAgenda,
    modifier::opinion::Opinion::{self, *},
};

/// PlayerYieldLead and PlayerHappinessLead take AsInt *before* abs.
/// The two signed ratios floor independently when parsed as Q8.
fn lead(a: i64, b: i64, delta: i64, ratio: i64) -> Option<AgendaLead> {
    if a.max(b) <= 0 || ((a - b) >> 8).abs() < delta {
        return None;
    }
    let high = ratio * 256 / 100;
    let low = (ratio * 256 + 99) / 100;
    if b >= a * high >> 8 {
        Some(High)
    } else if a >= b * low >> 8 {
        Some(Low)
    } else {
        None
    }
}

fn known(s: &GameState, owner: PlayerId, other: PlayerId, turns: u32) -> bool {
    let d = s.diplomacy();
    d.has_met(owner, other) && s.turn().saturating_sub(d.get(owner, other).met_turn) >= turns
}

fn record(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion, value: i32) {
    w.set_opinion(
        owner,
        other,
        kind,
        OpinionScore {
            value,
            active: value != 0,
            turns_since_change: 0,
        },
    );
}

fn apply(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    other: PlayerId,
    kinds: [Opinion; 2],
    sample: Option<AgendaLead>,
) {
    for (kind, sign) in kinds.into_iter().zip([High, Low]) {
        record(
            w,
            owner,
            other,
            kind,
            if sample == Some(sign) {
                kind.def().amount
            } else {
                0
            },
        );
    }
}

mod civic;
pub(crate) mod districts;
pub(crate) mod environment;
pub(super) mod minors;
pub(crate) mod religious;
pub(crate) mod strength;
pub(crate) use civic::{draw, nationalism};

// PlayerMilitaryStrengthLead converts signed Q8 arguments to float
// before multiplication. The product is not truncated to whole strength.
fn army(a: i32, b: i32) -> Option<AgendaLead> {
    signed_lead(a, b, 5, 307)
}

// PlayerGotGreatPerson uses the same signed ratios with a smaller delta.
fn signed_lead(a: i32, b: i32, minimum: u32, ratio_q8: i32) -> Option<AgendaLead> {
    if a.max(b) <= 0 || a.abs_diff(b) < minimum {
        return None;
    }
    if b as f32 >= a as f32 * (ratio_q8 as f32 / 256.0) {
        Some(High)
    } else if a as f32 >= b as f32 * ((ratio_q8 + 1) as f32 / 256.0) {
        Some(Low)
    } else {
        None
    }
}

pub(crate) mod comparisons;
pub(crate) use comparisons::Comparison;

pub(super) fn activate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    strength::ambiorix(w, owner, other);
    minors::activate(w, owner, other);
    comparisons::activate(w, owner, other);
    let p = w.state().players().get(owner).unwrap();
    let agendas = p.random_agendas();
    match p.leader {
        Some(leader @ (Leader::Alexander | Leader::Cyrus | Leader::LadyTrieu))
            if known(w.state(), owner, other, 10) =>
        {
            war_agenda(w, owner, other, leader)
        }
        Some(Leader::JohnCurtin) if known(w.state(), owner, other, 10) => {
            let s = w.state();
            let d = s.diplomacy();
            let occupied = s
                .players()
                .get(other)
                .unwrap()
                .cities
                .iter()
                .filter_map(|&id| s.cities().get(id))
                .filter(|c| c.occupied)
                .filter_map(|c| c.owner_before_occupation)
                .filter(|&prior| {
                    !s.is_at_war(owner, prior)
                        && d.get(owner, prior).history.denounced_on.is_none()
                        && d.get(prior, owner).history.denounced_on.is_none()
                })
                .count();
            record(
                w,
                owner,
                other,
                CurtinOccupation,
                occupied as i32 * CurtinOccupation.def().amount,
            );
        }
        Some(Leader::Montezuma)
            if known(w.state(), owner, other, 10) && !luxury_sampled(w.state(), owner, other) =>
        {
            luxury_opinion(w, owner, other)
        }
        Some(Leader::Gandhi) if known(w.state(), owner, other, 10) => {
            let mut req = w.state().diplomacy().requirements(owner, other);
            if !req.peacekeeper_contact_mature {
                req.peacekeeper_contact_mature = true;
                w.set_requirements(owner, other, req);
                peacekeeper(w, owner, other);
            }
        }
        Some(Leader::Gorgo) if known(w.state(), owner, other, 10) => {
            let value = w.shield_score(owner, other);
            record(w, owner, other, WithYourShield, value);
        }
        Some(Leader::Lautaro) if known(w.state(), owner, other, 10) => {
            // The gaining and losing modifiers clamp opposite halves of one signed count.
            let net = w
                .state()
                .players()
                .get(other)
                .unwrap()
                .net_loyalty_transfers;
            record(
                w,
                owner,
                other,
                SpiritOfTucapel,
                net.clamp(-3, 3) * SpiritOfTucapel.def().amount,
            );
        }
        Some(Leader::MenelikII) => {
            let score = super::neighbors::highlands(w.state(), owner, other);
            record(w, owner, other, EthiopianHighlands, score)
        }
        Some(Leader::Philip | Leader::Mvemba) => religious::activate(w, owner, other),
        Some(Leader::Saladin) if known(w.state(), owner, other, 10) => {
            religious::saladin(w, owner, other)
        }
        Some(Leader::BasilII) if known(w.state(), owner, other, 30) => {
            religious::zealot(w, owner, other)
        }
        Some(Leader::EleanorFrance | Leader::EleanorEngland)
            if known(w.state(), owner, other, 10) =>
        {
            angevin(w, owner, other)
        }
        Some(Leader::GenghisKhan) if known(w.state(), owner, other, 10) => {
            horse_lord(w, owner, other)
        }
        Some(Leader::Joao) if known(w.state(), owner, other, 30) => {
            exploration(w, owner, other, [JoaoLeading, JoaoLagging])
        }
        Some(Leader::SimonBolivar) if known(w.state(), owner, other, 10) => {
            let promoted = |id| {
                w.state()
                    .players()
                    .get(id)
                    .unwrap()
                    .units
                    .iter()
                    .filter_map(|&uid| w.state().units().get(uid))
                    .filter(|u| u.level > 0)
                    .count() as i32
            };
            let value = promotion_score(promoted(owner), promoted(other));
            record(w, owner, other, PromotedUnits, value);
        }
        Some(Leader::Wilhelmina) if known(w.state(), owner, other, 30) => {
            billionaire(w, owner, other)
        }
        Some(Leader::Jayavarman) if known(w.state(), owner, other, 10) => {
            end_to_suffering(w, owner, other)
        }
        Some(Leader::Poundmaker) if known(w.state(), owner, other, 10) => {
            w.iron_confederacy(owner, other)
        }
        Some(Leader::Tamar) if known(w.state(), owner, other, 10) => {
            let mut req = w.state().diplomacy().requirements(owner, other);
            if !req.walls_contact_mature {
                req.walls_contact_mature = true;
                w.set_requirements(owner, other, req);
                walls(w, owner, other);
            }
        }
        Some(Leader::MansaMusa) => income(w, owner, other, LordOfMines, 10),
        Some(Leader::Jadwiga) => yields(w, owner, other, 1, [SaintHigh, SaintLow]),
        Some(Leader::Seondeok) => yields(w, owner, other, 2, [CheomseongdaeHigh, CheomseongdaeLow]),
        _ => {}
    }
    for agenda in agendas.into_iter().flatten() {
        sample(w, owner, other, agenda);
    }
}

/// CityLiberated checks the liberator's entire history at contact and on
/// liberation. Once a living, known recipient qualifies, it stays satisfied.
pub(crate) fn curtin_liberation(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let d = s.diplomacy();
    if !s
        .players()
        .get(owner)
        .is_some_and(|p| p.leader == Some(Leader::JohnCurtin))
        || !s
            .players()
            .get(other)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        || !d.has_met(owner, other)
        || d.opinion(owner, other, CurtinLiberation).active
    {
        return;
    }
    if s.players().iter().any(|(id, p)| {
        p.alive && d.has_met(owner, id) && d.get(other, id).history.cities_liberated > 0
    }) {
        record(
            w,
            owner,
            other,
            CurtinLiberation,
            CurtinLiberation.def().amount,
        );
    }
}

// Exactly one of the two inverse requirements is active after contact matures.
fn luxury_sampled(s: &GameState, owner: PlayerId, other: PlayerId) -> bool {
    [DesiredLuxury, NoDesiredLuxury]
        .into_iter()
        .any(|kind| s.diplomacy().opinion(owner, other, kind).active)
}

fn luxury_opinion(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    use economy::luxuries::{Supply, inventory};
    let s = w.state();
    let ours = inventory(s, s.players().get(owner).unwrap());
    let theirs = inventory(s, s.players().get(other).unwrap());
    // GetAvailableResourceAmount keeps negative balances after pillage.
    let net = |r: Supply| r.domestic - r.exported + r.imported;
    let desired = s.rules().resources.iter().any(|r| {
        r.class == c6_rules::ResourceClass::Luxury
            && net(ours[r.kind.index()]) == 0
            && net(theirs[r.kind.index()]) > 0
    });
    apply(
        w,
        owner,
        other,
        [DesiredLuxury, NoDesiredLuxury],
        Some(if desired { High } else { Low }),
    );
}

pub(crate) fn luxuries_changed(w: &mut WorldMut<'_>, changed: &[PlayerId]) {
    let n = w.state().players().slot_count();
    for i in 0..n {
        let owner = PlayerId::from_index(i);
        let s = w.state();
        if !s
            .players()
            .get(owner)
            .is_some_and(|p| p.alive && p.leader == Some(Leader::Montezuma))
        {
            continue;
        }
        for index in s.diplomacy().met_mask(owner).iter_ones() {
            let other = PlayerId::from_index(index);
            if (changed.contains(&owner) || changed.contains(&other))
                && luxury_sampled(w.state(), owner, other)
            {
                luxury_opinion(w, owner, other);
            }
        }
    }
}

// PlayerIsNotWarmonger tests the signed balance of every met major,
// including the opposite direction. It listens to the subject's turn.
fn peacekeeper(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let d = s.diplomacy();
    let clear = s.players().iter().all(|(id, p)| {
        !p.alive
            || p.kind != PlayerKind::Major
            || !d.has_met(owner, id)
            || d.get(id, other).grievances == d.get(other, id).grievances
    });
    record(
        w,
        owner,
        other,
        Peacekeeper,
        if clear { Peacekeeper.def().amount } else { 0 },
    );
}

pub(super) fn peacekeeper_turn(w: &mut WorldMut<'_>, other: PlayerId) {
    for i in 0..w.state().diplomacy().tracked_pairs().len() {
        let (owner, subject, ref req) = w.state().diplomacy().tracked_pairs()[i];
        if subject == other && req.peacekeeper_contact_mature {
            peacekeeper(w, owner, other);
        }
    }
}

fn war_agenda(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, leader: Leader) {
    let s = w.state();
    let p = s.players().get(other).unwrap();
    let since = |turn| s.turn().saturating_sub(turn) as i32;
    let (kind, value) = match leader {
        Leader::Alexander => {
            let at_war = s.players().iter().any(|(id, enemy)| {
                enemy.alive && enemy.kind == PlayerKind::Major && s.is_at_war(other, id)
            });
            let value = if at_war {
                ShortLifeGlory.def().amount + p.wars_declared.min(5) as i32
            } else {
                let last = p.war_initiated_turn.max(p.war_received_turn.unwrap_or(0));
                -6 - since(last) / 40
            };
            (ShortLifeGlory, value)
        }
        Leader::Cyrus => {
            let value = match p.surprise_war_turn {
                None => -6,
                Some(turn) => {
                    p.surprise_wars_declared as i32
                        + (Opportunist.def().amount - since(turn) / 3).max(0)
                }
            };
            (Opportunist, value)
        }
        Leader::LadyTrieu => {
            let sign = if s.is_at_war(owner, other) { -1 } else { 1 };
            if s.diplomacy()
                .opinion(owner, other, TrieuDefender)
                .value
                .signum()
                == sign
            {
                return;
            }
            (TrieuDefender, sign)
        }
        _ => unreachable!(),
    };
    record(w, owner, other, kind, value);
}

fn promotion_score(ours: i32, theirs: i32) -> i32 {
    // 10% is truncated to Q8 before multiplying the owner's count.
    let step = (25 * ours + 128) >> 8;
    if ours < 5 || step == 0 {
        0
    } else {
        ((theirs - ours) / step).clamp(-4, 4) * PromotedUnits.def().amount
    }
}

fn exploration(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kinds: [Opinion; 2]) {
    let tiles = |id| w.state().players().get(id).unwrap().discovered.count_ones() as i32;
    apply(
        w,
        owner,
        other,
        kinds,
        signed_lead(tiles(owner), tiles(other), 5, 281),
    );
}

fn population(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let total = |id| {
        w.state()
            .players()
            .get(id)
            .unwrap()
            .cities
            .iter()
            .filter_map(|&id| w.state().cities().get(id))
            .map(|c| i32::from(c.population))
            .sum()
    };
    apply(
        w,
        owner,
        other,
        [HighPopulation, LowPopulation],
        signed_lead(total(owner), total(other), 3, 281),
    );
}

// PlayerPopulationLead listens to any city founding or population change.
pub(crate) fn population_changed(w: &mut WorldMut<'_>) {
    for i in 0..w.state().diplomacy().tracked_pairs().len() {
        let s = w.state();
        let (owner, other, ref req) = s.diplomacy().tracked_pairs()[i];
        if req.population_contact_mature
            && [owner, other]
                .into_iter()
                .all(|id| s.players().get(id).is_some_and(|p| p.alive))
        {
            population(w, owner, other);
        }
    }
}

fn billionaire(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let outgoing = || s.trade_routes().iter().filter(|(_, r)| r.owner == other);
    let incoming = outgoing()
        .filter(|(_, r)| {
            s.cities()
                .get(r.destination)
                .is_some_and(|c| c.owner == owner)
        })
        .count();
    let value = if incoming > 0 {
        incoming as i32 * Billionaire.def().amount
    } else if outgoing().next().is_some()
        && !s.players().get(other).unwrap().units.iter().any(|&id| {
            s.units().get(id).is_some_and(|u| {
                u.kind == c6_core::UnitKind::Trader && u.last_trade_partner == owner
            }) && !outgoing().any(|(_, r)| r.trader_unit == id)
        })
    {
        -12
    } else {
        0
    };
    record(w, owner, other, Billionaire, value);
}

fn end_to_suffering(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let majors = s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major);
    let (pop, count) = majors
        .flat_map(|(_, p)| &p.cities)
        .filter_map(|&id| s.cities().get(id))
        .fold((0, 0), |(sum, n), c| (sum + u32::from(c.population), n + 1));
    let average = pop / count.max(1);
    let cities = &s.players().get(other).unwrap().cities;
    let mut large = 0;
    let mut sites = 0;
    for &id in cities {
        let c = s.cities().get(id).unwrap();
        large += usize::from(u32::from(c.population) > average);
        sites += c
            .districts
            .iter()
            .filter_map(|&d| s.districts().get(d))
            .filter(|d| {
                d.completed && s.rules().district(d.kind).role == c6_rules::DistrictRole::HolySite
            })
            .count();
    }
    let share = |n: usize, low: f32, high: f32| {
        if cities.is_empty() {
            return 0;
        }
        let ratio = n as f32 / cities.len() as f32;
        if ratio > high * 0.01 {
            4
        } else if ratio < low * 0.01 {
            -4
        } else {
            0
        }
    };
    record(
        w,
        owner,
        other,
        EndToSuffering,
        share(large, 35., 65.) + share(sites, 25., 50.),
    );
}

fn horse_lord(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    use c6_rules::UnitClass::{HeavyCavalry, LightCavalry};
    let s = w.state();
    let mounted = |id| {
        s.players()
            .get(id)
            .unwrap()
            .units
            .iter()
            .filter_map(|&uid| s.units().get(uid))
            .any(|u| {
                matches!(
                    s.rules().unit(u.kind).promotion_class,
                    LightCavalry | HeavyCavalry
                )
            })
    };
    // XP2 only assigns the two bonuses based on presence. Losing the
    // observer's last mounted unit leaves the previous score in place.
    if mounted(owner) {
        let value = if mounted(other) { -6 } else { 7 };
        record(w, owner, other, HorseLord, value);
    }
}

fn angevin(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let cities = |id| {
        s.players()
            .get(id)
            .unwrap()
            .cities
            .iter()
            .filter_map(|&id| s.cities().get(id))
    };
    let (mut pop, mut count) = (0, 0);
    for c in cities(other) {
        if cities(owner)
            .filter(|home| s.board().geometry().distance(c.plot, home.plot) <= 10)
            .nth(1)
            .is_some()
        {
            pop += u32::from(c.population);
            count += 1;
        }
    }
    let value = if count > 0 {
        let ours = cities(owner).map(|c| u32::from(c.population)).sum::<u32>()
            / cities(owner).count() as u32;
        let ratio = (pop / count) as f32 / ours as f32;
        if ratio > 110.0 * 0.01 {
            8
        } else if ratio < 70.0 * 0.01 {
            -8
        } else {
            0
        }
    } else {
        0
    };
    record(w, owner, other, AngevinEmpire, value);
}

fn income(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion, delay: u32) {
    let s = w.state();
    if !known(s, owner, other, delay) {
        return;
    }
    // Unmet majors and the owner rank too.
    let net = s.players().get(other).unwrap().treasury_income.net;
    let mut rank = 1;
    let mut majors = 0;
    for (_, player) in s.players().iter() {
        if player.alive && player.kind == PlayerKind::Major {
            majors += 1;
            rank += usize::from(player.treasury_income.net > net);
        }
    }
    let value = match kind.rank_bracket(rank, majors) {
        Some(High) => kind.def().amount,
        Some(Low) => -kind.def().amount,
        None => 0,
    };
    record(w, owner, other, kind, value);
}

fn yields(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    other: PlayerId,
    index: usize,
    kinds: [Opinion; 2],
) {
    let s = w.state();
    if known(s, owner, other, 30) {
        let amount = |id| s.players().get(id).unwrap().agenda_yields_q8[index];
        apply(
            w,
            owner,
            other,
            kinds,
            lead(amount(owner), amount(other), 5, 115),
        );
    }
}

pub(super) fn ideologue(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, same: bool) {
    apply(
        w,
        owner,
        other,
        [IdeologueSame, IdeologueDifferent],
        Some(if same { High } else { Low }),
    );
}

fn sample(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, agenda: RandomAgenda) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    let q = s.players().get(other).unwrap();
    let d = s.diplomacy();
    let known = s.turn().saturating_sub(d.get(owner, other).met_turn);
    if agenda == RandomAgenda::Intolerant {
        religious::activate(w, owner, other);
        return;
    }
    if known < 30 {
        return;
    }
    match agenda {
        RandomAgenda::Ideologue => ideologue(w, owner, other, p.government == q.government),
        RandomAgenda::Explorer => exploration(w, owner, other, [ExplorerLeading, ExplorerLagging]),
        RandomAgenda::Populous => {
            let mut req = d.requirements(owner, other);
            if !req.population_contact_mature {
                req.population_contact_mature = true;
                w.set_requirements(owner, other, req);
                population(w, owner, other);
            }
        }
        RandomAgenda::Paranoid => record(
            w,
            owner,
            other,
            Paranoid,
            strength::paranoia(s, owner, other),
        ),
        RandomAgenda::Zealot => religious::zealot(w, owner, other),
        RandomAgenda::MoneyGrubber => income(w, owner, other, MoneyGrubber, 30),
        RandomAgenda::Airpower if q.has_tech(c6_core::TechKind::Flight) => {
            let result = army(p.air_military_strength, q.air_military_strength);
            apply(w, owner, other, [HighAirpower, LowAirpower], result);
        }
        RandomAgenda::StandingArmy => {
            let result = army(p.land_military_strength, q.land_military_strength);
            apply(w, owner, other, [HighStandingArmy, LowStandingArmy], result);
        }
        RandomAgenda::FunLoving => {
            let mut req = d.requirements(owner, other);
            if !req.agenda_contact_mature {
                req.agenda_contact_mature = true;
                w.set_requirements(owner, other, req);
                apply(
                    w,
                    owner,
                    other,
                    [HighHappiness, LowHappiness],
                    req.happiness_lead,
                );
            }
        }
        RandomAgenda::Industrialist => yields(w, owner, other, 0, [HighIndustry, LowIndustry]),
        RandomAgenda::Devout => yields(w, owner, other, 1, [HighFaith, LowFaith]),
        RandomAgenda::Technophile => yields(w, owner, other, 2, [HighScience, LowScience]),
        RandomAgenda::Cultured => yields(w, owner, other, 3, [HighCulture, LowCulture]),
        _ => {}
    }
}

/// Stats::DoTurnActivate follows the turn-start comparison. These are
/// summed city yields, excluding empire-level income and overflow.
pub(crate) fn stats(w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    // Industrialist can first attach at Nationalism. Its initial comparison
    // needs both players' previous Stats even if no opening draw used them.
    if p.kind != PlayerKind::Major {
        return;
    }
    let mut totals = [0; 4];
    for &city in &p.cities {
        let y = economy::opening_yields(s, city);
        totals[0] += y.production_q8;
        totals[1] += y.income.faith;
        totals[2] += y.income.science;
        totals[3] += y.income.culture;
    }
    if totals != p.agenda_yields_q8 {
        w.set_agenda_yields(actor, totals);
    }
}

fn happiness(s: &GameState, player: PlayerId) -> Option<i64> {
    let cities = &s.players().get(player)?.cities;
    if cities.is_empty() {
        return None;
    }
    let sum: i64 = cities
        .iter()
        .map(|&id| economy::happiness_index(economy::city_net_amenities(s, id)) as i64)
        .sum();
    Some(sum * 256 / cities.len() as i64)
}

// PlayerWallThreshold counts all wall types, including replacements.
// Only prerequisites on the observer restrict the denominator.
fn walls(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    let cities = &s.players().get(other).unwrap().cities;
    let (mut possible, mut unlocked, mut built) = (0, 0, 0);
    for b in s
        .rules()
        .available_buildings()
        .filter(|b| b.outer_defense_hp > 0)
    {
        possible += 1;
        if b.prereq_tech.is_none_or(|k| p.has_tech(k))
            && b.prereq_civic.is_none_or(|k| p.has_civic(k))
        {
            unlocked += 1;
        }
        built += cities
            .iter()
            .filter(|&&id| s.cities().get(id).unwrap().has_building(b.kind))
            .count();
    }
    let total = unlocked * cities.len();
    let score = possible * built;
    let result = if total == 0 {
        None
    } else if score > total {
        Some(High)
    } else if score * 2 < total {
        Some(Low)
    } else {
        None
    };
    apply(w, owner, other, [HighWalls, LowWalls], result);
}

// City and building signals also refresh Tamar. District-only signals do not.
pub(crate) fn walls_changed(w: &mut WorldMut<'_>, other: PlayerId) {
    for i in 0..w.state().diplomacy().tracked_pairs().len() {
        let s = w.state();
        let (owner, subject, ref req) = s.diplomacy().tracked_pairs()[i];
        if subject == other
            && req.walls_contact_mature
            && s.players().get(owner).is_some_and(|p| p.alive)
        {
            walls(w, owner, other);
        }
    }
}

pub(crate) fn building(w: &mut WorldMut<'_>, city: CityId) {
    if let Some(c) = w.state().cities().get(city) {
        walls_changed(w, c.owner);
    }
    structure(w, city);
}

/// Only building construction, destruction, pillage changes and district
/// construction/destruction invalidate the cached happiness comparison.
pub(crate) fn structure(w: &mut WorldMut<'_>, city: CityId) {
    let Some(player) = w.state().cities().get(city).map(|c| c.owner) else {
        return;
    };
    let count = w.state().players().slot_count();
    for index in 0..count {
        let owner = PlayerId::from_index(index);
        if !w
            .state()
            .players()
            .get(owner)
            .is_some_and(|p| p.alive && p.random_agendas().contains(&Some(RandomAgenda::FunLoving)))
        {
            continue;
        }
        let a = happiness(w.state(), owner);
        for i in 0..count {
            let other = PlayerId::from_index(i);
            if other == owner || (player != owner && player != other) {
                continue;
            }
            let s = w.state();
            if !s
                .players()
                .get(other)
                .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
            {
                continue;
            }
            let mut req = s.diplomacy().requirements(owner, other);
            let sample = a
                .zip(happiness(s, other))
                .and_then(|(a, b)| lead(a, b, 2, 130));
            if sample == req.happiness_lead {
                continue;
            }
            req.happiness_lead = sample;
            w.set_requirements(owner, other, req);
            if req.agenda_contact_mature {
                apply(w, owner, other, [HighHappiness, LowHappiness], sample)
            }
        }
    }
}

#[test]
fn directed_agenda_thresholds() {
    assert_eq!(lead(0, 0, 2, 130), None);
    assert_eq!(lead(3 * 256, 4 * 256, 2, 130), None);
    assert_eq!(lead(3 * 256, 4 * 256 + 1, 2, 130), Some(High));
    assert_eq!(lead(4 * 256 + 1, 3 * 256, 2, 130), None);
    assert_eq!(lead(6 * 256, 4 * 256, 2, 130), Some(Low));
    assert_eq!(lead(100 * 256, 100 * 294 - 1, 5, 115), None);
    assert_eq!(lead(100 * 256, 100 * 294, 5, 115), Some(High));
    assert_eq!(lead(100 * 294, 100 * 256, 5, 115), None);
    assert_eq!(lead(100 * 295, 100 * 256, 5, 115), Some(Low));
}

#[test]
fn standing_army_uses_signed_float_ratios_and_whole_delta() {
    assert_eq!(army(0, 4), None);
    assert_eq!(army(0, 5), Some(High));
    assert_eq!(army(256, 306), None);
    assert_eq!(army(256, 307), Some(High));
    assert_eq!(army(307, 256), None);
    assert_eq!(army(308, 256), Some(Low));
}

#[test]
fn bolivar_rounds_the_q8_step_after_multiplication() {
    assert_eq!(promotion_score(5, 9), 0);
    assert_eq!(promotion_score(6, 12), 12);
    assert_eq!(promotion_score(15, 14), -3);
    assert_eq!(promotion_score(16, 15), 0);
    assert_eq!(promotion_score(16, 14), -3);
}
