//! Per-governor promotions and decaying turns on site.
use crate::state::{Player, Report, world_mut::Output};
use c6_core::CityId;
use c6_rules::{GovernorKind as G, GovernorPromotion};
use serde::{Deserialize, Serialize};

/// Observable changes within a command, including intermediate postings
/// that can be removed again by an influence callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernorEvent {
    /// Positive grant before applying the lifetime title limit.
    TitlesGranted(u8),
    Appointed(G),
    Promoted(GovernorPromotion),
    Assigned(G, CityId),
    Established(G, CityId),
    Removed(G, CityId),
    Neutralized(G, u8),
    Recovered(G),
    /// The appointment title is earned before the separate appointment signal.
    BasePromotion(G),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Governors {
    /// Title opportunities and idle governor notices share this flag.
    pub considered: bool,
    /// Permanent title grants survive losing the Government Plaza.
    pub plaza_title: bool,
    pub building_titles: c6_core::BitMask128,
    pub neutralized: [u8; G::COUNT],
    pub earned: [u8; G::COUNT],
    /// Player::Governors ticks its roster in appointment order. A posting
    /// can be reassigned or decay without changing this position.
    pub appointments: Vec<G>,
    pub sites: Vec<(G, CityId, u8)>,
}

/// A power modifier whose city requirement was tested before Renewable
/// Energy was earned. A damaged annex and its repair can own separate copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenewableSource {
    Improvement(c6_core::PlotId),
    Building(c6_core::BuildingKind),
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
    pub(in crate::state) fn appoint_governor(&mut self, g: G, log: &mut Output) {
        if !self.has_governor(g) {
            self.governors.appointments.push(g);
            self.governors.considered = false;
            self.governor_titles = self.governor_titles.saturating_sub(1);
            self.governors.earned[g as usize] |= 1;
            // GameSummary counts the base promotion with subsequent promotions.
            // Only the second signal counts toward the number of governors.
            log.reports.progress.push(Report::GovernorChanged {
                player: self.id,
                event: GovernorEvent::BasePromotion(g),
            });
            log.reports.progress.push(Report::GovernorChanged {
                player: self.id,
                event: GovernorEvent::Appointed(g),
            });
        }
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
    /// Includes retained progress at a previous posting, which decays
    /// once per owner activation while the governor is elsewhere.
    pub fn governor_turns_remaining(&self, g: G, city: CityId) -> u8 {
        let elapsed = self
            .governors
            .sites
            .iter()
            .find_map(|&(who, at, n)| (who == g && at == city).then_some(n))
            .unwrap_or_default();
        g.turns_to_establish().saturating_sub(elapsed)
    }

    pub fn is_established(&self, g: G) -> bool {
        let city = self.governor_assignments[g as usize];
        city.is_some() && self.governor_turns_remaining(g, city) == 0
    }
    pub(in crate::state) fn unassign_governor(&mut self, city: CityId, log: &mut Output) {
        if let Some(g) = self.governor_at(city) {
            self.governors.earned[g as usize] |= 1;
            self.governors.considered = false;
            self.governor_assignments[g as usize] = CityId::NONE;
            log.reports.progress.push(Report::GovernorChanged {
                player: self.id,
                event: GovernorEvent::Removed(g, city),
            });
        }
    }
    pub(in crate::state) fn advance_governors(&mut self, log: &mut Output) {
        let mut seen = 0u8;
        let mut established = 0u8;
        self.governors.sites.retain_mut(|(g, city, n)| {
            if self.governor_assignments[*g as usize] == *city {
                if *n < g.turns_to_establish() {
                    *n += 1;
                    if *n == g.turns_to_establish() {
                        established |= 1 << (*g as usize);
                    }
                }
                seen |= 1 << (*g as usize);
            } else {
                *n = n.saturating_sub(1);
            }
            *n > 0
        });
        // Scenarios can seed assignments directly without appointments.
        // Visit any such entries last, in the default roster order.
        let roster = &self.governors.appointments;
        for g in roster
            .iter()
            .copied()
            .chain(G::ALL.into_iter().filter(|g| !roster.contains(g)))
        {
            let city = self.governor_assignments[g as usize];
            if established & (1 << (g as usize)) != 0 {
                log.reports.progress.push(Report::GovernorChanged {
                    player: self.id,
                    event: GovernorEvent::Established(g, city),
                });
            }
            let turns = &mut self.governors.neutralized[g as usize];
            if *turns > 0 {
                *turns -= 1;
                if *turns == 0 {
                    log.reports.progress.push(Report::GovernorChanged {
                        player: self.id,
                        event: GovernorEvent::Recovered(g),
                    });
                }
            }
            if city.is_some() && seen & (1 << (g as usize)) == 0 {
                self.governors.sites.push((g, city, 1));
            }
        }
    }
}
