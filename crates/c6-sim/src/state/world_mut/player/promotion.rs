use super::*;

impl WorldMut<'_> {
    pub fn promote_governor(&mut self, player: PlayerId, promotion: c6_rules::GovernorPromotion) {
        self.operation(|this| {
            this.state
                .changed(crate::state::derived::Change::Player(player));
            let r = this.rules;
            use crate::state::governors::RenewableSource::*;
            use c6_rules::{
                Channel, GovernorPromotion::RenewableEnergy, ModifierSource, Predicate, TargetKind,
            };
            let p = this.state.players.get(player).unwrap();
            // The promotion attaches its Gold effects immediately. Existing
            // power modifiers retain their last requirement result until the
            // source is detached or the governor leaves.
            if promotion == RenewableEnergy && p.is_established(promotion.governor()) {
                let id = p.facts.governor_assignments[promotion.governor() as usize];
                let c = this.state.cities.get(id).unwrap();
                let b = &this.state.board;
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
                for m in r.modifiers.slice(TargetKind::City, Channel::CityPower) {
                    if let ModifierSource::Building(k) = m.source
                        && c.has_operating_building(k)
                        && m.def.predicate == Predicate::EstablishedPromotion(promotion)
                    {
                        pending.push(Building(k));
                    }
                }
                if !pending.is_empty() {
                    this.edit_city(id, |c| c.pending_renewables = pending);
                }
            }
            this.change_posting(player, |p| {
                p.governor_titles -= 1;

                p.facts.governors.earned[promotion.governor() as usize] |= promotion.bit() | 1;
            });
        })
    }
}
