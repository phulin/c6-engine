use c6_core::PlayerId;
use c6_rules::{Difficulty, Leader};
use c6_sim::state::diplomacy::{FirstMeeting, FirstMeetingStage::*};
use c6_sim::{Command, DiplomacyOrder, Simulator};
use c6_view::PlayerView;

#[test]
fn only_the_human_sees_choices_and_the_city_stays_hidden_until_the_visit() {
    let human = PlayerId::new(1);
    let computer = PlayerId::new(0);
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let at = s.players().get(computer).unwrap().start_plot.unwrap();
    assert!(
        !s.players()
            .get(human)
            .unwrap()
            .discovered
            .contains(at.index())
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(human)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
    w.set_met(computer, human);
    w.set_first_meeting(FirstMeeting {
        human,
        computer,
        stage: NearRecipient,
        hospitality: Some(at),
    });
    let mut sim = Simulator::from_snapshot(s);
    for stage in [NearRecipient, VisitRecipient] {
        let view = PlayerView::from_simulator(&sim, human).unwrap();
        let choices = view.first_meeting_choices().collect::<Vec<_>>();
        assert_eq!(
            choices,
            [true, false].map(|positive| DiplomacyOrder::AnswerFirstMeeting {
                sender: computer,
                stage,
                positive
            })
        );
        for order in &choices {
            sim.validate(human, &Command::Diplomacy(order.clone()))
                .unwrap();
        }
        assert!(!view.is_discovered(at));
        assert_eq!(
            PlayerView::from_simulator(&sim, computer)
                .unwrap()
                .first_meeting_choices()
                .count(),
            0
        );
        sim.execute(human, Command::Diplomacy(choices[0].clone()))
            .unwrap();
    }
    let view = PlayerView::from_simulator(&sim, human).unwrap();
    assert!(view.is_discovered(at));
    assert_eq!(view.first_meeting_choices().count(), 0);
    assert_eq!(view.friendly_meeting_opinion_of_me(computer), Some(0));
    assert_eq!(
        PlayerView::from_simulator(&sim, computer)
            .unwrap()
            .friendly_meeting_opinion_of_me(human),
        Some(0)
    );
}
