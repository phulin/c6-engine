//! Recurring XP2 city-state effects. Envoy yields require effective tokens,
//! while Kilwa counts actual suzerainties, independent of shared privileges.
use crate::state::{City, GameState, PlayerKind, ProductionItem};
use Category::*;
use c6_core::{CityId, PlayerId, Yields};
use c6_rules::{CityStateCategory as Category, CompiledRules, EnvoyBuilding};

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Schedule {
    capital: Option<CityId>,
    kilwa: Option<CityId>,
    thresholds: [[i32; 3]; 6],
    suzerainties: [i32; 6],
    papal_primacy: i32,
}

mod kilwa;
pub(crate) use kilwa::{lost_patronage, retract_wonder};

impl Schedule {
    pub(crate) fn new(s: &GameState, owner: PlayerId) -> Self {
        let r = s.rules();
        let mut schedule = Self::default();
        // AllPlayers drops a defeated recipient even if Messenger is still
        // established. Revival tests the retained tokens immediately.
        let Some(p) = s
            .players()
            .get(owner)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
        else {
            return schedule;
        };
        let kilwa = r
            .suzerainty_wonder
            .and_then(|k| s.operating_wonder_city(k))
            .filter(|&id| s.cities().get(id).is_some_and(|city| city.owner == owner));
        for (id, minor) in s.players().iter() {
            let Some(kind) = minor
                .city_state
                .filter(|_| minor.alive && minor.kind == PlayerKind::CityState)
            else {
                continue;
            };
            let n = s.effective_envoys(owner, id);
            if n < 1 {
                continue;
            }
            schedule.capital = Some(p.capital);
            let index = kind.category() as usize;
            // PlayerIsAtPeace also requires contact. A city-state joining
            // its patron's war can leave the defender's tokens in place.
            if s.diplomacy().city_state_peace(owner, id) {
                let row = &mut schedule.thresholds[index];
                row[0] += 1;
                row[1] += i32::from(n >= 3);
                row[2] += i32::from(n >= 6);
                if n >= 6
                    && kind.category() == Industrial
                    && let Some(faith) = crate::progression::religion::benefits::founder_faith(s, p)
                    && s.religions()
                        .get(faith)
                        .is_some_and(|r| r.founder_belief == c6_core::BeliefId::PapalPrimacy)
                    && crate::progression::culture::majority_religion(s, minor) == Some(faith)
                {
                    schedule.papal_primacy += 1;
                }
            }
            if n >= 3 && kilwa.is_some() && s.suzerain(id) == Some(owner) {
                schedule.kilwa = kilwa;
                schedule.suzerainties[index] += 1;
            }
        }
        schedule
    }

    fn grant(
        &self,
        r: &CompiledRules,
        flat: &mut Yields,
        production: Option<Category>,
        category: Category,
        tier: usize,
    ) {
        let (idx, amount) = if r.content.ethiopia {
            let base = tier.max(1);
            (
                base - 1,
                base as i32 * if category == Trade { 2 } else { 1 },
            )
        } else {
            if tier == 3 {
                return;
            }
            (tier, if category == Trade && tier == 0 { 4 } else { 2 })
        };
        add(
            flat,
            category,
            production,
            100 * amount * self.thresholds[category as usize][idx],
        );
    }

    // The Ethiopia Pack's religious Consulate grant alone omits CityStatesOnly.
    // CopyBuildings clears this ordinary adjustment even in a city
    // without a Diplomatic Quarter. Other envoy grants survive the copy.
    pub(super) fn consulate_faith(&self, r: &CompiledRules) -> i32 {
        if !r.content.ethiopia {
            return 0;
        }
        let mut grant = Yields::ZERO;
        self.grant(r, &mut grant, None, Religious, 2);
        grant.faith / 100
    }

    pub(super) fn building(
        &self,
        s: &GameState,
        city: &City,
        def: &c6_rules::BuildingDef,
        production: Option<Category>,
    ) -> Yields {
        let r = s.rules();
        let original = def.replaces.unwrap_or(def.kind);
        if s.mapped_building(city.owner, original) != def.kind {
            return Yields::ZERO;
        }
        let mut flat = Yields::ZERO;
        let mut apply = |category, tier| self.grant(r, &mut flat, production, category, tier);
        match def.replaces.map_or(def, |k| r.building(k)).envoy {
            Some(EnvoyBuilding::Category(category, tier)) => apply(category, tier.into()),
            Some(EnvoyBuilding::Consulate) => {
                for category in Category::ALL {
                    apply(category, 2)
                }
                flat.faith -= 100 * city.erased_consulate_faith;
            }
            Some(EnvoyBuilding::Chancery) => {
                for category in Category::ALL {
                    apply(category, 3)
                }
            }
            None => {}
        }
        flat
    }

    pub(super) fn production_category(order: Option<ProductionItem>) -> Option<Category> {
        match order {
            Some(ProductionItem::Unit(_) | ProductionItem::Formation { .. }) => Some(Militaristic),
            Some(
                ProductionItem::District { .. }
                | ProductionItem::Building(_)
                | ProductionItem::Wonder { .. }
                | ProductionItem::RepairDistrict(_)
                | ProductionItem::RepairBuilding(_),
            ) => Some(Industrial),
            _ => None,
        }
    }

    /// Base yield (hundredths), additive percentages and production-kind Q8 ticks.
    pub(crate) fn yields(
        &self,
        s: &GameState,
        c: &City,
        order: Option<ProductionItem>,
    ) -> (Yields, Yields, i32) {
        // Losing the last envoy can leave a negative ordinary grant.
        if self.capital.is_none() && c.erased_consulate_faith == 0 {
            return (
                Yields::ZERO,
                Yields::ZERO,
                self.production_q8(c, Self::production_category(order)),
            );
        }
        let r = s.rules();
        let production = Self::production_category(order);
        let mut flat = Yields::ZERO;
        if self.papal_primacy > 0
            && matches!(
                order,
                Some(ProductionItem::District { .. } | ProductionItem::RepairDistrict(_))
            )
        {
            for &id in &c.districts {
                if s.districts().get(id).is_some_and(|d| {
                    d.completed && r.district(d.kind).role == c6_rules::DistrictRole::IndustrialZone
                }) {
                    flat.production += 100 * self.papal_primacy;
                }
            }
        }
        if self.capital == Some(c.id) {
            for category in Category::ALL {
                self.grant(r, &mut flat, production, category, 0)
            }
        }
        for bi in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            let def = &r.buildings[bi];
            flat += self.building(s, c, def, production);
        }
        (flat, self.percent(c), self.production_q8(c, production))
    }

    pub(super) fn percent(&self, c: &City) -> Yields {
        let mut percent = Yields::ZERO;
        if let Some(host) = self.kilwa {
            for category in Category::ALL {
                let n = self.suzerainties[category as usize];
                let layers = i32::from(n >= 1 && c.id == host) + i32::from(n >= 2);
                add(&mut percent, category, None, 15 * layers);
            }
        }
        percent
    }
}
fn add(y: &mut Yields, category: Category, production: Option<Category>, amount: i32) {
    match category {
        Scientific => y.science += amount,
        Religious => y.faith += amount,
        Trade => y.gold += amount,
        Cultural => y.culture += amount,
        Industrial | Militaristic if production == Some(category) => y.production += amount,
        _ => {}
    }
}
