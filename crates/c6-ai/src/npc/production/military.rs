//! Military pressure and unit comparisons for minor production. Enemy
//! contributors come exclusively from units in the actor's observation.
use super::*;
use crate::npc::homeland::Reviews;
use c6_rules::{Domain, UnitClass, UnitDef};
use c6_sim::combat::neutral_efficiency;

type CityRank = ((i32, i32, i32), std::cmp::Reverse<u8>);

#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::npc) struct Military {
    pub threat: Option<i32>,
    pub defensive: bool,
    pub major_war: bool,
    pub major_wars: i32,
    pub any_threat: bool,
    pub(in crate::npc) preference: i32,
    pub(super) idle_convoy: bool,
    pub(in crate::npc) naval: bool,
    prior_techs: c6_core::BitMask128,
    opponents: Vec<(UnitKind, bool, c6_core::PlayerId)>,
}

/// The economic controller precedes tactical recruitment. Choose among
/// paying units in roster order, then test the winner's Delete command.
/// A veto (for example, damage) stops the pass rather than skipping ahead.
pub(super) fn reduce_maintenance(
    v: &PlayerView<'_>,
    claimed: impl Fn(c6_core::UnitId) -> bool,
) -> Option<(c6_sim::UnitOrder, i64)> {
    let discount = v.unit_maintenance_discount();
    let (unit, u) = v
        .units_in_slot_order()
        .filter(|(id, u)| !claimed(*id) && v.rules().unit(u.kind).maintenance > discount)
        .min_by_key(|&(id, u)| {
            (
                u.promotions.count(),
                v.remembered_plot(u.plot).and_then(|p| p.owner()) != Some(v.actor()),
                v.observed_weapon(id, c6_rules::AttackMode::Melee).unwrap(),
            )
        })?;
    let saved = v.rules().unit(u.kind).maintenance - discount;
    v.can_delete(unit)
        .then_some((c6_sim::UnitOrder::Delete { unit }, i64::from(saved) * 256))
}

/// CityBuild::DoTurn repeats the highest ranked purchase while it succeeds.
/// A blocked spawn or unaffordable winner ends the loop for this city.
pub(super) fn emergency(
    v: &PlayerView<'_>,
    city: &City,
    memory: &[Sighting],
    prior: c6_core::BitMask128,
    reviews: &Reviews,
    budget: &mut Savings,
) -> Option<CityOrder> {
    if v.player().gold <= 0 {
        return None;
    }
    let military = Military::reviewed(v, city, memory, prior, reviews);
    military.threat?;
    let (_, item) = v
        .iter_city_construction(city.id)
        .filter_map(|item| {
            let ProductionItem::Unit(kind) = item else {
                return None;
            };
            let d = v.rules().unit(kind);

            Some((military.city_rank(v, city.id, d)?, item))
        })
        .max_by_key(|&(rank, _)| rank)?;
    buy(v, budget, city.id, item, true)
}

fn strength(u: &UnitDef) -> i32 {
    i32::from(u.melee.max(u.ranged))
}
fn scout(u: &UnitDef) -> bool {
    u.flags.explorer
}
/// Military::UpgradeUnits selects only one strictly positive gain and
/// keeps the first tied unit in the player's list.
pub(super) fn upgrade(
    v: &PlayerView<'_>,
    budget: &mut Savings,
    memory: &[Sighting],
    prior_techs: c6_core::BitMask128,
) -> Option<c6_sim::UnitOrder> {
    let mut best = None;
    let mut gain = 0;
    let (_, city) = v.owned_cities().next()?;
    let mut analysis = None;
    for (unit, u) in v.units_in_slot_order() {
        // Military tests the upgrade manager. The command's additional
        // movement check happens only after Economic debits its accounts.
        let (Some(target), Some(price)) = (v.upgrade_target(unit), v.upgrade_terms(unit)) else {
            continue;
        };
        if !budget.can_upgrade(price) {
            continue;
        }
        let comparison =
            analysis.get_or_insert_with(|| Military::assess(v, city, memory, prior_techs));
        let delta = comparison.efficiencies(v, v.rules().unit(target)).1
            - comparison.efficiencies(v, v.rules().unit(u.kind)).1;
        if delta > gain {
            gain = delta;
            best = Some((unit, price));
        }
    }
    let (unit, price) = best?;
    budget.upgrade(price);
    v.upgrade_quote(unit)
        .is_some()
        .then_some(c6_sim::UnitOrder::UpgradeUnit { unit })
}

impl Military {
    pub fn assess(
        v: &PlayerView<'_>,
        city: &City,
        memory: &[Sighting],
        prior_techs: c6_core::BitMask128,
    ) -> Self {
        let home = crate::npc::homeland::assess(v, city, memory);
        Self::calculate(
            v,
            memory,
            prior_techs,
            home.priority(),
            home.defensive(),
            home.priority().is_some()
                || v.owned_cities().any(|(id, c)| {
                    id != city.id
                        && crate::npc::homeland::assess(v, c, memory)
                            .priority()
                            .is_some()
                }),
        )
    }

    pub(super) fn reviewed(
        v: &PlayerView<'_>,
        city: &City,
        memory: &[Sighting],
        prior: c6_core::BitMask128,
        reviews: &Reviews,
    ) -> Self {
        let review = reviews.get(city);
        Self::calculate(
            v,
            memory,
            prior,
            review.and_then(|r| r.priority()),
            review.is_some_and(|r| r.defensive(city)),
            v.owned_cities()
                .any(|(_, c)| reviews.get(c).and_then(|r| r.priority()).is_some()),
        )
    }

    fn calculate(
        v: &PlayerView<'_>,
        memory: &[Sighting],
        prior_techs: c6_core::BitMask128,
        threat: Option<i32>,
        defensive: bool,
        any_threat: bool,
    ) -> Self {
        let p = v.player();
        let r = v.rules();
        let reference = i32::from(
            p.highest_melee_strength
                .max(p.highest_ranged_strength)
                .max(1),
        );
        let regional = |k: UnitKind| {
            let power = strength(r.unit(k));
            if power + 20 > reference { power } else { 0 }
        };
        let mut own = 0;
        let mut regions = v.player().primary_regions.clone();
        for (id, c) in v.owned_cities() {
            let center = v.npc_region(c.plot);
            if !regions.contains(&center) {
                regions.push(center);
            }
            if center != 0 {
                for plot in v.city_radius(id) {
                    let region = v.npc_region(plot);
                    if region != 0 && !regions.contains(&region) {
                        regions.push(region);
                    }
                }
            }
        }
        let local = |plot| regions.contains(&v.npc_region(plot));
        let mut known = v.iter_known_players().collect::<Vec<_>>();
        // Met players missing from the live roster were eliminated.
        // Unmet reports can still come from barbarian attacks.
        let relevant = |id| id == v.actor() || !v.has_met(id) || known.iter().any(|p| p.0 == id);
        let opponents = memory
            .iter()
            .filter(|report| {
                let d = r.unit(report.kind);
                relevant(report.owner) && d.melee > 0 && !scout(d) && !p.unit_obsolete(d)
            })
            .map(|report| {
                (
                    report.kind,
                    report.owner != v.actor() && v.is_at_war(report.owner),
                    report.owner,
                )
            })
            .collect();
        for u in memory
            .iter()
            .filter(|u| u.owner == v.actor() && u.age <= 2 && local(u.plot))
        {
            own += regional(u.kind);
        }
        let mut needed = 0;
        for (_, c) in v.owned_cities() {
            needed += i32::from(c.population.isqrt());
            if let Some(ProductionItem::Unit(k) | ProductionItem::Formation { kind: k, .. }) =
                c.queue.first().map(|q| q.item)
            {
                own += regional(k);
            }
        }
        let mut enemy = 0;
        let mut other = 0;
        let mut minimum = -128;

        let mut major_wars = 0;
        let foreign = memory.iter().filter(|s| {
            s.owner != v.actor()
                && s.age <= 2
                && local(s.plot)
                && v.rules().unit(s.kind).is_combat()
        });
        for u in foreign.clone() {
            if !v.has_met(u.owner) && !known.iter().any(|x| x.0 == u.owner) {
                known.push((u.owner, u.side, v.is_at_war(u.owner)));
            }
        }
        for (id, kind, war) in known {
            let barbarian = kind == PlayerKind::Barbarian;
            let major = kind == PlayerKind::Major;
            let at_war = war && !barbarian;
            major_wars += i32::from(at_war && major);
            let mut army = 0;
            for u in foreign.clone().filter(|u| u.owner == id) {
                army += regional(u.kind);
            }
            if war {
                enemy = enemy.max(army);
                if !barbarian {
                    minimum += 128;
                }
            } else {
                other = other.max(army);
            }
        }
        // Military::Update and CalculateDefendersNeeded. War footing in
        // response to recently lost cities applies only to major players.
        let desired = reference * p.cities.len() as i32;
        let mut boost = if own < enemy {
            (enemy - own) * 256 / 20
        } else if own < desired {
            (desired - own) / reference * 256
        } else if own > enemy + 20 {
            if own + 60 < other {
                ((other - own - 60) * 256 / 40).min(512)
            } else {
                ((enemy - own.max(other - 60)) * 256 / 40).min(768)
            }
        } else {
            0
        };
        boost = if boost < -minimum {
            0
        } else {
            boost.max(minimum)
        };
        if !any_threat {
            boost = boost.min(512);
        }
        Self {
            threat,
            major_war: major_wars > 0,
            major_wars,
            defensive,
            any_threat,
            // Free Cities skip CalculateDefendersNeeded.
            idle_convoy: v
                .owned_units()
                .any(|(_, u)| u.kind == UnitKind::SupplyConvoy),
            naval: false,
            preference: 256
                + boost
                + if p.kind == PlayerKind::FreeCities {
                    0
                } else {
                    25 * needed
                },
            opponents,
            prior_techs,
        }
    }

    /// CalculateBestUnits includes retained obsolete types. For locked
    /// units, use only the previous analysis's positive-turn proposals.
    pub(in crate::npc) fn tracked(&self, v: &PlayerView<'_>, d: &UnitDef) -> bool {
        let player = v.player();
        v.trainable_unit_type(d.kind)
            && (!player.unit_obsolete(d) || v.owned_units().any(|(_, u)| u.kind == d.kind))
            && (player.has_unit_prerequisites(d)
                || d.prereq_tech
                    .is_some_and(|tech| self.prior_techs.contains(tech.index())))
    }

    /// CalculateBestUnitsInCity scales both rankings by copies. The raw
    /// value used by unit upgrades is independent of the training city.
    pub(super) fn city_rank(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
        d: &UnitDef,
    ) -> Option<CityRank> {
        if d.prereq_resource
            .is_some_and(|k| v.available_strategic_resource(k) <= 0)
        {
            return None;
        }
        let n = v.trained_copies(city, d.kind)?;
        let (enemy, all, strength) = self.efficiencies(v, d);
        Some((
            (enemy * n, all * n, strength),
            std::cmp::Reverse(d.collection_index),
        ))
    }

    /// UnitProduction averages reciprocal matchup efficiencies over known
    /// armies. With no samples XP2 starts each entry at one.
    pub fn efficiencies(&self, v: &PlayerView<'_>, d: &UnitDef) -> (i32, i32, i32) {
        if !self.tracked(v, d) {
            return (0, 0, 0);
        }
        let mut all = 0i64;
        let mut enemies = 0i64;
        let mut count = 0i64;
        for &(k, war, _) in &self.opponents {
            let score = neutral_efficiency(v.rules().unit(k), d);
            all += score;
            if war {
                count += 1;
                enemies += score;
            }
        }
        let divisor = d
            .ai_maintenance()
            .and_then(|resource| v.net_military_supply(resource))
            .map_or(1, |net| (1 - net).max(1));
        let inverse = |n: i64, total: i64| {
            let raw = if self.opponents.is_empty() {
                256
            } else if total <= 0 {
                0
            } else {
                (65536 * n / total) as i32
            };
            (if d.flags.unique { raw * 5 / 4 } else { raw }) / divisor
        };
        (
            inverse(count, enemies),
            inverse(self.opponents.len() as i64, all),
            strength(d),
        )
    }

    // OperationTeam::UpdateUnits requests a unit type. CityBuild tests
    // the specific city's eligibility and time limit when bidding later.
    pub(in crate::npc) fn reinforcement(
        &self,
        v: &PlayerView<'_>,
        enemy: c6_core::PlayerId,
        previous: Option<UnitKind>,
        preference: impl Fn(UnitKind) -> Option<bool>,
    ) -> Option<UnitKind> {
        let eligible = |k| {
            let d = v.rules().unit(k);
            v.trainable_unit_type(k)
                && v.player().has_unit_prerequisites(d)
                && !v.player().unit_obsolete(d)
                && d.prereq_resource
                    .is_none_or(|r| v.available_strategic_resource(r) > 0)
        };
        if let Some(k) = previous.filter(|&k| eligible(k) && preference(k).is_some()) {
            return Some(k);
        }
        let mut candidates = Vec::new();
        for &k in &v.rules().trainable_units {
            let Some(priority) = preference(k) else {
                continue;
            };
            let d = v.rules().unit(k);
            if !eligible(k)
                || d.ai_maintenance().is_some_and(|resource| {
                    // Only a fresh GetBestUnitWith bid must leave a
                    // surplus after both military and plant demand.
                    let plants = v
                        .player()
                        .power_fuel
                        .iter()
                        .find(|(r, _)| *r == resource)
                        .map_or(0, |&(_, amount)| amount);
                    v.net_military_supply(resource)
                        .is_some_and(|net| net <= plants)
                })
            {
                continue;
            }
            // OffenseSortAgainst ranks the named opponent first. This
            // reciprocal has a denominator floor of one and no bonuses.
            let mut total = 0;
            let mut n = 0;
            for &(kind, _, owner) in &self.opponents {
                if owner == enemy {
                    total += neutral_efficiency(v.rules().unit(kind), d);
                    n += 1;
                }
            }
            let local = if self.opponents.is_empty() {
                256
            } else {
                65536 * n / total.max(256)
            };
            let rank = self.efficiencies(v, d);
            candidates.push((local, rank, d.collection_index, priority, k));
        }
        candidates
            .sort_by_key(|&(local, rank, index, ..)| (std::cmp::Reverse((local, rank)), index));
        // After sorting, a replacement must improve *both* aggregate
        // matchups, unless this is the first preferred role.
        let mut best = None;
        let mut preferred = false;
        let (mut hostile, mut all) = (-1, -1);
        for (_, (h, a, _), _, priority, k) in candidates {
            if priority && !preferred || priority == preferred && h > hostile && a > all {
                preferred = priority;
                hostile = h;
                all = a;
                best = Some(k);
            }
        }
        best
    }

    pub(in crate::npc) fn assigned(
        &mut self,
        v: &PlayerView<'_>,
        army: &crate::npc::homeland::StandingArmy,
        operations: &[crate::npc::NpcOperation],
    ) {
        if self.idle_convoy {
            self.idle_convoy = v.owned_units().any(|(id, u)| {
                u.kind == UnitKind::SupplyConvoy
                    && !operations.iter().any(|op| op.members().contains(&id))
            });
        }
        if v.player().kind == PlayerKind::CityState {
            self.preference -= 25 * army.assigned_count(v);
        }
    }
    pub(in crate::npc) fn combat_preference(&self) -> i32 {
        (self.preference - if self.naval { 231 } else { 0 }).max(0)
    }
    pub fn unit_income(&self, v: &PlayerView<'_>, city: &City, d: &UnitDef) -> Option<i32> {
        if d.flags.can_found_city || d.flags.spy || (!self.major_war && v.player().units.len() >= 6)
        {
            return None;
        }
        if d.resource_upkeep > 0
            && d.prereq_resource
                .and_then(|r| v.net_military_supply(r))
                .is_some_and(|net| net <= 0)
        {
            return Some(0);
        }
        let mut value = self.efficiencies(v, d).1;
        // ValueManager applies the obsolete-in-use premium before the
        // city strength bonus. Absent types have zero raw efficiency.
        if v.player().unit_obsolete(d) {
            value *= 3;
        }
        if d.melee > v.player().highest_melee_strength {
            value += 128 * v.player().cities.len() as i32;
        }
        if d.domain == Domain::Air {
            if let Some((used, total)) = v.aerodrome_capacity(city.id) {
                value += 256
                    * if used == 0 {
                        30
                    } else {
                        (total - used).max(0) * 5
                    };
            }
        } else if d.domain == Domain::Sea && d.ranged == 0 && !v.coastal_city(city.id) {
            let harbor = city
                .districts
                .iter()
                .filter_map(|&id| v.own_district(id))
                .find(|site| {
                    site.completed && v.rules().district(site.kind).role == DistrictRole::Harbor
                })?;
            if v.remembered_plot(harbor.plot)?.feature == c6_rules::Feature::Lake {
                return None;
            }
        }
        if d.flags.wmd_capable {
            value += 2 * 256 + self.major_wars * 256;
        }
        value *= v.trained_copies(city.id, d.kind)?;
        if let Some(res) = d.prereq_resource
            && v.available_strategic_resource(res) == 0
            && !v
                .owned_cities()
                .flat_map(|(id, _)| v.city_radius(id))
                .filter_map(|p| v.remembered_plot(p))
                .any(|m| {
                    m.owner() == Some(v.actor()) && m.resource == res && m.improvement.is_none()
                })
        {
            return Some(0);
        }
        // Apply the promotion preference before upkeep. The minor has
        // no favored religion for the religious purchase-only units.
        if matches!(
            d.promotion_class,
            UnitClass::Recon | UnitClass::NavalCarrier | UnitClass::Religious | UnitClass::Apostle
        ) {
            value = 0;
        }
        // The minor's missing naval explorers cancel the baseline. Strategy
        // adds +150% naval and -90% land independently of that penalty.
        value = match d.domain {
            Domain::Land => value * self.combat_preference() >> 8,
            Domain::Sea => {
                if self.naval {
                    value * 384 >> 8
                } else {
                    0
                }
            }
            Domain::Air => value * 3,
        };
        use c6_rules::Difficulty::*;
        if matches!(v.player().difficulty(), Some(Settler | Chieftain | Warlord)) {
            value -= value::gold(
                v,
                256 * (d.maintenance - v.unit_maintenance_discount()).max(0),
            );
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fresh_reinforcement_requires_an_oil_surplus_but_retained_request_only_checks_stock() {
        let rules = c6_rules::stock_rules();
        // XP2 checks the actual training resource (Niter) separately
        // from the Oil upkeep row selected by the AI unit index.
        let musketman = rules.unit(UnitKind::Musketman);
        assert_eq!(musketman.ai_maintenance(), Some(c6_core::ResourceKind::Oil));
        let oil = rules.resource(c6_core::ResourceKind::Oil);
        for (stock, demand, fresh, retained) in [
            (1, 2, true, true),
            (1, 3, false, true),
            (1, 4, false, true),
            (0, 0, false, false),
        ] {
            values::with_city(
                |w, actor, city| {
                    let center = w.state().cities().get(city).unwrap().plot;
                    w.set_resource(center, c6_core::ResourceKind::Oil);
                    w.grant_tech(actor, oil.reveal_tech.unwrap());
                    w.grant_tech(actor, musketman.prereq_tech.unwrap());
                    w.set_strategic_stock(actor, c6_core::ResourceKind::Niter, stock);
                    w.add_power_fuel(actor, (c6_core::ResourceKind::Oil, demand));
                },
                |eval| {
                    let v = eval.v;
                    assert_eq!(v.net_military_supply(c6_core::ResourceKind::Oil), Some(3));
                    let choose = |previous| {
                        eval.military
                            .reinforcement(v, c6_core::PlayerId::new(1), previous, |k| {
                                (k == musketman.kind).then_some(false)
                            })
                    };
                    assert_eq!(choose(None), fresh.then_some(musketman.kind));
                    assert_eq!(
                        choose(Some(musketman.kind)),
                        retained.then_some(musketman.kind)
                    );
                    assert_eq!(eval.military.efficiencies(v, musketman).1, 256);
                },
            );
        }
    }
}
