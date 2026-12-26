//! Military pressure and unit comparisons for minor production. Enemy
//! contributors come exclusively from units in the actor's observation.
use super::*;
use c6_rules::{Domain, UnitClass, UnitDef};
use c6_sim::combat::{COMBAT_FORECAST_ROLL, compute_damage};

pub(super) struct Military {
    pub threat: Option<i32>,
    pub defensive: bool,
    pub major_war: bool,
    pub outmatched: bool,
    preference: i32,
    opponents: Vec<(UnitKind, bool)>,
}

fn strength(u: &UnitDef) -> i32 {
    i32::from(u.melee.max(u.ranged))
}
fn attacker(u: &UnitDef) -> i32 {
    strength(u).max(i32::from(u.bombard))
}
fn scout(u: &UnitDef) -> bool {
    u.promotion_class == UnitClass::Recon
}
fn eligible(u: &UnitDef) -> bool {
    u.melee > 0
        && !matches!(
            u.promotion_class,
            UnitClass::Recon | UnitClass::NavalCarrier
        )
}

impl Military {
    pub fn assess(v: &PlayerView<'_>, city: &City) -> Self {
        let p = v.player();
        let r = v.rules();
        let defense = v.own_city_defense(city.id).unwrap_or(1);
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
        let mut defenders = 0;
        let mut opponents = Vec::new();
        for (_, u) in v.owned_units() {
            let d = r.unit(u.kind);
            own += regional(u.kind);
            if eligible(d) {
                opponents.push((u.kind, false));
                defenders += i32::from(d.domain != Domain::Air);
            }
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
        let mut threat = None;
        let mut under_attack = false;
        let mut major_war = false;
        let mut outmatched = false;
        let foreign = v.visible_foreign_units();
        let mut known = v.known_players();
        for u in &foreign {
            if !known.iter().any(|x| x.0 == u.owner)
                && let Some(k) = v.observed_owner_kind(u.id)
            {
                known.push((u.owner, k, v.is_at_war(u.owner)));
            }
        }
        for (id, kind, war) in known {
            let barbarian = kind == PlayerKind::Barbarian;
            let major = kind == PlayerKind::Major;
            let at_war = war && !barbarian;
            major_war |= at_war && major;
            let radius = if major { 5 } else { 3 };
            let mut pressure = 0;
            let mut close = 0;
            let mut army = 0;
            for u in foreign.iter().filter(|u| u.owner == id) {
                let d = r.unit(u.kind);
                if eligible(d) && !d.obsolete_tech.is_some_and(|k| p.has_tech(k)) {
                    opponents.push((u.kind, war));
                }
                army += regional(u.kind);
                outmatched |= at_war && major && i32::from(d.melee) > defense;
                let distance = v.distance(city.plot, u.plot);
                if distance > radius || !d.is_combat() {
                    continue;
                }
                if distance <= 2 {
                    close += 1;
                }
                if scout(d) || (barbarian && d.promotion_class == UnitClass::AntiCavalry) {
                    continue;
                }
                let power = strength(d).max(if d.bombard > 0 {
                    i32::from(d.bombard) + 20
                } else {
                    0
                });
                if d.bombard > 0 || power > defense - if d.ranged > 0 { 15 } else { 5 } {
                    pressure += power;
                }
            }
            if war {
                enemy = enemy.max(army);
                if !barbarian {
                    minimum += 128;
                }
            } else {
                other = other.max(army);
            }
            if threat.is_some()
                || !(major || barbarian || at_war)
                || v.relation(id).is_some_and(|rel| rel.friendship)
            {
                continue;
            }
            under_attack |= close > 2;
            let hostile = barbarian || at_war;
            if (at_war && under_attack) || pressure >= defense + if hostile { 5 } else { 20 } {
                threat = Some(if hostile {
                    2 + i32::from(city.districts.len() > 2)
                        + 2 * i32::from(p.capital == city.id)
                        + i32::from(v.owns_wonder_in(city.id))
                        + i32::from(city.population / 5)
                } else {
                    1
                });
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
        if threat.is_none() {
            boost = boost.min(512);
        }
        Self {
            threat,
            major_war,
            defensive: threat.is_some() && (city.hp < city.max_hp || under_attack),
            outmatched,
            preference: 256 + boost + 25 * (needed - defenders),
            opponents,
        }
    }

    /// UnitProduction averages reciprocal matchup efficiencies over known
    /// armies. With no samples XP2 starts each entry at one.
    pub fn efficiencies(&self, v: &PlayerView<'_>, d: &UnitDef) -> (i32, i32, i32) {
        let mut all = 0i64;
        let mut enemies = 0i64;
        let mut count = 0i64;
        for &(k, war) in &self.opponents {
            let score = i64::from(efficiency(v.rules().unit(k), d));
            all += score;
            if war {
                count += 1;
                enemies += score;
            }
        }
        let inverse = |n: i64, total: i64| {
            if self.opponents.is_empty() {
                256
            } else if total <= 0 {
                0
            } else {
                (65536 * n / total) as i32
            }
        };
        (
            inverse(count, enemies),
            inverse(self.opponents.len() as i64, all),
            strength(d),
        )
    }

    pub fn unit_income(&self, v: &PlayerView<'_>, d: &UnitDef) -> Option<i32> {
        if !eligible(d)
            || d.flags.can_found_city
            || d.build_charges
            || d.flags.spy
            || (!self.major_war && v.player().units.len() >= 6)
        {
            return None;
        }
        let mut value = self.efficiencies(v, d).1;
        if d.melee > v.player().highest_melee_strength {
            value += 128 * v.player().cities.len() as i32;
        }
        if d.domain == Domain::Land {
            value = value * self.preference >> 8;
        }
        Some(value)
    }
}

// UnitEfficiencyManager uses damage in both attack directions. Ranged
// exchanges do not deal retaliation damage. Longer range can buy free turns.
fn efficiency(a: &UnitDef, b: &UnitDef) -> i32 {
    if a.kind == b.kind {
        return 256;
    }
    let kill = |att: &UnitDef, def: &UnitDef| {
        let damage = compute_damage(
            attacker(att),
            i32::from(def.melee),
            COMBAT_FORECAST_ROLL,
            100,
        );
        let counter = if def.range == 0 {
            compute_damage(
                i32::from(att.melee),
                i32::from(def.melee),
                COMBAT_FORECAST_ROLL,
                100,
            )
        } else {
            0
        };
        let free = if def.range >= att.base_movement
            && def.range > att.range
            && def.anti_air == 0
            && att.anti_air == 0
        {
            i32::from(
                def.range
                    .saturating_sub(1)
                    .div_ceil(att.base_movement.max(1)),
            )
        } else {
            0
        };
        free * 256 + 25600 / (damage + counter).max(1)
    };
    let base = kill(b, a) * 256 / kill(a, b).max(1);
    if b.domain == Domain::Air && a.anti_air > 0 {
        base + base.max(i32::from(a.anti_air) * 12)
    } else if a.domain == Domain::Air && b.anti_air > 0 {
        (base - i32::from(b.anti_air) * 12).max(0)
    } else {
        base
    }
}
