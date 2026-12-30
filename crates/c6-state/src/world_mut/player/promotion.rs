use super::*;

impl<S: crate::WorldSystems> WorldMut<'_, S> {
    pub fn promote_governor(&mut self, player: PlayerId, promotion: c6_rules::GovernorPromotion) {
        self.promote_governor_with_rules(c6_rules::stock_rules().0, player, promotion);
    }

    pub fn promote_governor_with_rules(
        &mut self,
        r: &c6_rules::CompiledRules,
        player: PlayerId,
        promotion: c6_rules::GovernorPromotion,
    ) {
        use crate::governors::RenewableSource::*;
        use c6_rules::{
            Channel, GovernorPromotion::RenewableEnergy, ModifierSource, Predicate, TargetKind,
        };
        let p = self.state.players.get(player).unwrap();
        // The promotion attaches its Gold effects immediately. Existing
        // power modifiers retain their last requirement result until the
        // source is detached or the governor leaves.
        if promotion == RenewableEnergy && p.is_established(promotion.governor()) {
            let id = p.governor_assignments[promotion.governor() as usize];
            let c = self.state.cities.get(id).unwrap();
            let b = &self.state.board;
            let mut pending = Vec::new();
            for &q in &c.territory {
                if b.city_owner(q) == Some(id)
                    && b.improvement(q)
                        .is_some_and(|k| r.improvement(k).renewable_power > 0)
                {
                    for _ in 0..b.improvement_power_sources(q) {
                        pending.push(Improvement(q));
                    }
                }
            }
            for m in r
                .modifiers
                .candidates(TargetKind::City, Channel::CityPower, None)
            {
                if let ModifierSource::Building(k) = m.source
                    && c.has_operating_building(k)
                    && m.def.predicate == Predicate::EstablishedPromotion(promotion)
                {
                    pending.push(Building(k));
                }
            }
            if !pending.is_empty() {
                self.edit_city(id, |c| c.pending_renewables = pending);
            }
        }
        self.change_posting(player, |p, log| {
            p.governor_titles -= 1;
            log.reports.progress.push(Report::GovernorChanged {
                player,
                event: GovernorEvent::Promoted(promotion),
            });
            p.governors.earned[promotion.governor() as usize] |= promotion.bit() | 1;
        });
    }
}
