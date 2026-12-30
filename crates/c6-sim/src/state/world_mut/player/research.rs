use super::*;

// XP2 pops a completed front, then skips every already owned successor.
// An off-front grant leaves the displayed path intact until then.
fn advance<K: Copy>(tail: &mut Vec<K>, known: impl Fn(K) -> bool) -> Option<K> {
    let next = tail.iter().position(|&k| !known(k));
    let front = next.map(|i| tail[i]);
    tail.drain(..next.map_or(tail.len(), |i| i + 1));
    front
}

impl PlayerEdit<'_> {
    pub fn trigger_boost(&mut self, reward: c6_rules::boosts::Reward) -> bool {
        use c6_rules::boosts::Reward::*;
        let changed = match reward {
            Eureka(t) => self.player.tech_boosts.insert(t.index()),
            Inspiration(c) => self.player.civic_boosts.insert(c.index()),
        };
        if changed {
            // TriggerBoost reports AsInt before a quest, dedication or
            // chained completion can change the account.
            let progress = match reward {
                Eureka(t) => self.player.tech_progress[t.index()],
                Inspiration(c) => self.player.civic_progress[c.index()],
            };
            self.output.events.push(crate::GameEvent::ResearchBoosted {
                player: self.player.id,
                reward,
                progress_before: progress.div_euclid(100),
            });
        }
        changed
    }

    /// Barbarian::Manager calls SetTech directly. Each OnTechAdded listener
    /// sees the tree after that grant, before the next definition is visited.
    pub fn grant_barbarian_tech(&mut self, tech: TechKind) {
        assert_eq!(self.kind, crate::state::PlayerKind::Barbarian);
        if self.insert_tech(tech) {
            self.player
                .research_reports
                .push(crate::state::research::Report {
                    activation_grant: true,
                    completion: ResearchCompletion::Technology {
                        player: self.player.id,
                        tech,
                    },
                    known: self.player.techs,
                });
        }
    }

    pub fn clear_research_reports(&mut self) {
        self.player.research_reports.clear();
    }

    fn capture_research(&mut self, item: ResearchCompletion) {
        if self.alive
            && (matches!(
                self.kind,
                crate::state::PlayerKind::CityState | crate::state::PlayerKind::FreeCities
            ) || (self.kind == crate::state::PlayerKind::Barbarian
                && matches!(item, ResearchCompletion::Technology { .. })))
        {
            let known = match item {
                ResearchCompletion::Technology { .. } => self.techs,
                ResearchCompletion::Civic { .. } => self.civics,
            };
            self.player
                .research_reports
                .push(crate::state::research::Report {
                    activation_grant: false,
                    completion: item,
                    known,
                });
        }
    }

    /// A completion is distinct from setting known research during setup.
    pub fn complete_tech(&mut self, kind: TechKind) {
        self.add_researched_tech(kind);
        self.finish_tech(kind);
    }

    /// OnTechAdded sees the ownership mask before any nested grants.
    pub fn add_researched_tech(&mut self, kind: TechKind) {
        self.insert_tech(kind);
        self.capture_research(ResearchCompletion::Technology {
            player: self.player.id,
            tech: kind,
        });
    }

    /// SetResearchProgress returns from SetTech before reporting and
    /// advancing past any successors completed by its listeners.
    pub fn finish_tech(&mut self, kind: TechKind) {
        debug_assert!(self.has_tech(kind));
        self.set_tech_progress_precise(kind.index(), 0);
        #[cfg(feature = "native-replay")]
        self.output.tech_choices.insert(self.player.id.index());
        self.output.events.push(crate::GameEvent::TechCompleted {
            player: self.player.id,
            tech: kind,
        });
        if self.current_tech == Some(kind) {
            let known = self.techs;
            self.player.current_tech = advance(&mut self.player.queued_techs, |item| {
                known.contains(item.index())
            });
        }
    }
    pub fn complete_civic(&mut self, kind: CivicKind) {
        self.add_researched_civic(kind, 0);
        self.finish_civic(kind);
    }

    /// OnCivicCompleted captures the minor's vote before any nested boosts.
    pub fn add_researched_civic(&mut self, kind: CivicKind, titles: u8) {
        self.insert_civic(kind);
        self.capture_research(ResearchCompletion::Civic {
            player: self.player.id,
            civic: kind,
        });
        if titles > 0 {
            self.set_governor_titles(self.governor_titles.saturating_add(titles));
        }
    }

    /// SetCulturalProgress reports discovery after all SetCivic listeners return.
    pub fn finish_civic(&mut self, kind: CivicKind) {
        debug_assert!(self.has_civic(kind));
        #[cfg(feature = "native-replay")]
        self.output.civic_choices.push((self.player.id, kind));
        self.set_civic_progress_precise(kind.index(), 0);
        self.output.events.push(crate::GameEvent::CivicCompleted {
            player: self.player.id,
            civic: kind,
        });
        if self.current_civic == Some(kind) {
            let known = self.civics;
            self.player.current_civic = advance(&mut self.player.queued_civics, |item| {
                known.contains(item.index())
            });
        }
    }
}
