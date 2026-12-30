//! Most entries of a bucket belong to policies, buildings or promotions
//! that the subject doesn't have. Rule those out by type before evaluating.
use super::*;
use c6_rules::Sources;

#[derive(Clone, Copy)]
pub(super) struct Present<'a> {
    state: &'a GameState,
    target: TargetKind,
    player: Option<&'a crate::state::Player>,
    city: Option<&'a crate::state::City>,
    unit: Option<&'a crate::state::Unit>,
}

impl<'a> Present<'a> {
    #[inline]
    pub fn new(state: &'a GameState, ctx: &EvalContext, target: TargetKind) -> Self {
        Self {
            state,
            target,
            player: state.players().get(ctx.player),
            city: ctx.city.get(state),
            unit: ctx.unit.get(state),
        }
    }

    /// Whether any source could pass `source_is_active`.
    #[inline]
    fn any(&self, sources: &Sources) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        match sources {
            Sources::Any => true,
            Sources::Belief => {
                player.pantheon.is_some()
                    || player.religion.is_some()
                    || self.city.is_some_and(|c| c.majority_religion().is_some())
            }
            Sources::Policy(mask) => player
                .active_policies
                .iter()
                .any(|k| mask.contains(k.index())),
            Sources::Government(mask) => mask.contains(player.government.index()),
            // These find the building in another city.
            Sources::Building(_)
                if matches!(self.target, TargetKind::Player | TargetKind::Plot) =>
            {
                true
            }
            Sources::Building(mask) => self
                .city
                .is_some_and(|c| mask.intersects(&c.buildings.into())),
            Sources::District(mask) => self.city.is_some_and(|c| {
                c.districts
                    .iter()
                    .filter_map(|&id| self.state.districts().get(id))
                    .any(|d| mask.contains(d.kind.index()))
            }),
            Sources::Promotion(mask) => self.unit.is_some_and(|u| mask.intersects(&u.promotions)),
            Sources::Unit(mask) => self.unit.is_some_and(|u| mask.contains(u.kind.index())),
        }
    }

    /// The shared entries worth evaluating, in catalog order.
    #[inline]
    pub fn entries<'r>(
        self,
        rules: &'r CompiledRules,
        target: TargetKind,
        channel: Channel,
    ) -> impl Iterator<Item = &'r CompiledModifier> + use<'a, 'r> {
        rules
            .modifiers
            .runs(target, channel)
            .iter()
            .filter(move |run| self.any(&run.sources))
            .flat_map(|run| rules.modifiers.run(run))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipping_absent_sources_keeps_every_active_entry_in_order() {
        let rules = c6_rules::stock_rules();
        let mut state = crate::Simulator::new_stock(Default::default()).snapshot();
        let owner = PlayerId::new(0);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let (settler, uid) = {
            let units = &w.state().players().get(owner).unwrap().units;
            (units[0], units[1])
        };
        let plot = w.state().units().get(settler).unwrap().plot;
        let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, plot, "City".into());
        let all = &rules.rules;
        let shared = all.global_modifiers.iter();
        let mut hooks = Vec::new();
        for m in shared
            .chain(all.beliefs.iter().flat_map(|d| &d.modifiers))
            .chain(all.policies.iter().flat_map(|d| &d.modifiers))
            .chain(all.governments.iter().flat_map(|d| &d.modifiers))
            .chain(all.buildings.iter().flat_map(|d| &d.modifiers))
            .chain(all.buildings.iter().flat_map(|d| &d.empire_modifiers))
            .chain(all.districts.iter().flat_map(|d| &d.modifiers))
            .chain(all.wonders.iter().flat_map(|d| &d.modifiers))
            .chain(all.promotions.iter().flat_map(|d| &d.modifiers))
            .chain(all.units.iter().flat_map(|d| &d.modifiers))
        {
            if !hooks.contains(&(m.target, m.channel)) {
                hooks.push((m.target, m.channel));
            }
        }
        let mut matched = 0;
        for step in 0..60 {
            fn nth<T>(list: &[T], i: usize) -> &T {
                &list[i % list.len()]
            }
            w.edit_city(city, |c| {
                c.buildings.insert(nth(&all.buildings, step).kind.index());
                if step % 3 == 0 {
                    let k = nth(&all.buildings, step / 2).kind;
                    c.pillaged_buildings.insert(k.index());
                }
            });
            w.edit_unit(uid, |u| {
                u.kind = nth(&all.units, step).kind;
                u.promotions = Default::default();
                u.promotions
                    .insert(nth(&all.promotions, step * 2).kind.index());
            });
            let mut p = w.player_mut(owner).unwrap();
            *p.active_policies_mut() = vec![
                nth(&all.policies, step).kind,
                nth(&all.policies, step * 3).kind,
            ];
            p.set_government(nth(&all.governments, step).kind);
            w.claim_pantheon(owner, nth(&all.beliefs, step).id);
            let s = w.state();
            for ctx in [
                EvalContext::for_player(owner),
                EvalContext::for_city(owner, city),
                EvalContext::for_unit(owner, uid, plot),
            ] {
                for &(target, channel) in &hooks {
                    let actual: Vec<_> = matching_modifiers(rules, s, target, channel, &ctx)
                        .map(std::ptr::from_ref)
                        .collect();
                    let leader = s.players().get(owner).unwrap().leader;
                    let expected: Vec<_> = rules
                        .modifiers
                        .slice(target, channel)
                        .iter()
                        .chain(rules.modifiers.traits(leader, target, channel))
                        .filter(|m| active(rules, s, &ctx, m))
                        .map(std::ptr::from_ref)
                        .collect();
                    assert_eq!(actual, expected, "step {step}, {target:?} {channel:?}");
                    matched += actual.len();
                }
            }
        }
        assert!(matched > 1000, "{matched}");
    }
}
