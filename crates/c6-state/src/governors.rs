//! Per-governor promotions and decaying turns on site.
use crate::Player;
use c6_core::CityId;
use c6_rules::{GovernorKind as G, GovernorPromotion};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Governors {
    /// Title opportunities and idle governor notices share this flag.
    pub considered: bool,
    /// Permanent title grants survive losing the Government Plaza.
    pub plaza_title: bool,
    pub building_titles: c6_core::BitMask128,
    pub neutralized: [u8; G::COUNT],
    pub earned: [u8; G::COUNT],
    pub sites: Vec<(G, CityId, u8)>,
}

impl Governors {
    pub fn need_tick(&self, assignments: &[CityId; G::COUNT]) -> bool {
        self.neutralized.iter().any(|&n| n > 0)
            || !self.sites.is_empty()
            || assignments.iter().any(|c| c.is_some())
    }
}

impl Player {
    /// Established posting and the Puppeteer multiplier, independent of sent envoys.
    pub fn ambassador(&self) -> Option<(CityId, i32)> {
        if !self.is_established(G::Amani) {
            return None;
        }
        let doubled =
            self.governors.earned[G::Amani as usize] & GovernorPromotion::Puppeteer.bit() != 0;
        Some((
            self.governor_assignments[G::Amani as usize],
            1 + i32::from(doubled),
        ))
    }

    pub fn governor_at(&self, city: CityId) -> Option<G> {
        G::ALL
            .into_iter()
            .find(|&g| city.is_some() && self.governor_assignments[g as usize] == city)
    }
    pub fn has_governor(&self, g: G) -> bool {
        self.governors.earned[g as usize] != 0 || self.governor_assignments[g as usize].is_some()
    }
    pub fn can_appoint_governor(&self, g: G) -> bool {
        self.governor_titles > 0 && !self.has_governor(g)
    }
    pub(crate) fn appoint_governor(&mut self, g: G) {
        if !self.has_governor(g) {
            self.governors.considered = false;
            self.governor_titles = self.governor_titles.saturating_sub(1);
        }
        self.governors.earned[g as usize] |= 1;
    }
    pub fn governor_title_count(&self, g: G) -> u8 {
        (self.governors.earned[g as usize] | u8::from(self.has_governor(g))).count_ones() as u8
    }
    pub fn can_promote_governor(&self, promotion: GovernorPromotion) -> bool {
        let g = promotion.governor();
        let mask = self.governors.earned[g as usize] | 1;
        self.governor_titles > 0
            && self.has_governor(g)
            && mask & promotion.bit() == 0
            && mask & promotion.prerequisites() != 0
    }
    pub fn has_established_promotion(&self, city: CityId, promotion: GovernorPromotion) -> bool {
        let g = promotion.governor();
        self.governor_assignments[g as usize] == city
            && self.governors.earned[g as usize] & promotion.bit() != 0
            && self.is_established(g)
    }
    pub fn is_established(&self, g: G) -> bool {
        let city = self.governor_assignments[g as usize];
        city.is_some()
            && self
                .governors
                .sites
                .iter()
                .any(|&(who, at, n)| who == g && at == city && n >= g.turns_to_establish())
    }
    pub fn unassign_governor(&mut self, city: CityId) {
        if let Some(g) = self.governor_at(city) {
            self.governors.earned[g as usize] |= 1;
            self.governors.considered = false;
            self.governor_assignments[g as usize] = CityId::NONE;
        }
    }
    pub fn advance_governors(&mut self) {
        for turns in &mut self.governors.neutralized {
            *turns = turns.saturating_sub(1);
        }
        let mut seen = 0u8;
        self.governors.sites.retain_mut(|(g, city, n)| {
            if self.governor_assignments[*g as usize] == *city {
                *n = (*n + 1).min(g.turns_to_establish());
                seen |= 1 << (*g as usize);
            } else {
                *n = n.saturating_sub(1);
            }
            *n > 0
        });
        for g in G::ALL {
            let city = self.governor_assignments[g as usize];
            if city.is_some() && seen & (1 << (g as usize)) == 0 {
                self.governors.sites.push((g, city, 1));
            }
        }
    }
}
