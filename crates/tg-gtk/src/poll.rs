//! Accessible poll reader and voting dialog.
//!
//! The options are one keyboard region: Up/Down move, Enter or Space chooses,
//! and Tab leaves for Vote/Close. Rows are constructed with truthful radio or
//! checkbox roles because GTK accessible roles cannot change at runtime.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_core::types::{ChatId, Message, MessageContent, Poll, PollKind};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;

pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    message: &Message,
    on_close: Rc<dyn Fn()>,
) {
    let MessageContent::Poll(poll) = &message.content else {
        return;
    };
    let message_id = message.id;
    let poll = poll.clone();
    let can_vote = poll.can_vote()
        && (poll.allows_revoting || !poll.options.iter().any(|option| option.is_chosen));
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("poll-title"))
        .default_width(520)
        .default_height(560)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);
    // Choices and refused votes are said while this window is open, and
    // must be said from the window the user is in (invariant 61).
    announcer.add_root(&window);

    let content = crate::widgets::dialog_content(12);
    let heading = gtk::Label::builder()
        .label(&poll.question)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    content.append(&heading);

    let status = crate::widgets::status_label(poll_status(&poll, can_vote));
    content.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("poll-answers")),
        gtk::accessible::Property::Description(&if can_vote {
            t!("poll-answers-help-vote")
        } else {
            t!("poll-answers-help-results")
        }),
    ]);

    let selected = Rc::new(RefCell::new(
        poll.options
            .iter()
            .enumerate()
            .filter_map(|(index, option)| option.is_chosen.then_some(index as i32))
            .collect::<BTreeSet<_>>(),
    ));
    let initial = selected.borrow().clone();
    // Set while `setPollAnswer` is in flight, so a changed selection cannot
    // re-enable the button and send a second, conflicting answer.
    let submitting = Rc::new(Cell::new(false));
    // Rows follow the order TDLib gives this account (a shuffled poll's
    // own), while every index below stays a position in `poll.options`,
    // which is what `setPollAnswer` takes.
    let order: Rc<[usize]> = poll.display_order().into();
    for &index in order.iter() {
        let row = if can_vote {
            gtk::ListBoxRow::builder()
                .accessible_role(if poll.allows_multiple_answers {
                    gtk::AccessibleRole::Checkbox
                } else {
                    gtk::AccessibleRole::Radio
                })
                .build()
        } else {
            gtk::ListBoxRow::new()
        };
        row.set_widget_name(&format!("poll-option-{index}"));
        let label = option_label(&poll, index, !can_vote);
        row.update_property(&[gtk::accessible::Property::Label(&label)]);
        if can_vote {
            set_checked(&row, selected.borrow().contains(&(index as i32)));
        }
        let visual = gtk::Label::builder()
            .label(&label)
            .wrap(true)
            .xalign(0.0)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(12)
            .margin_end(12)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        row.set_child(Some(&visual));
        list.append(&row);
    }
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    content.append(&scroller);

    let buttons = crate::widgets::button_row();
    let vote = gtk::Button::builder()
        .label(t!("poll-vote"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .visible(can_vote)
        .build();
    let close = gtk::Button::with_label(&t!("common-close"));
    buttons.append(&close);
    buttons.append(&vote);
    content.append(&buttons);
    window.set_child(Some(&content));

    // What the button offers follows the selection: nothing while it is the
    // answer already on the server, and "Retract vote" — said, not implied —
    // when every choice of a multiple-answer poll has been cleared, because
    // that is what an empty answer does.
    //
    // Every widget a handler here reaches is captured weakly: each lives in
    // this window, and a strong capture would be a cycle — the vote button
    // holding the window that holds it — that keeps the dialog, the poll and
    // the selection alive after it closes.
    let refresh_vote: Rc<dyn Fn()> = Rc::new(clone!(
        #[weak]
        vote,
        #[strong]
        selected,
        #[strong]
        submitting,
        move || {
            let action = vote_action(&selected.borrow(), &initial);
            let label = if action == Some(VoteAction::Retract) {
                t!("poll-retract-vote")
            } else {
                t!("poll-vote")
            };
            if vote.label().as_deref() != Some(label.as_str()) {
                vote.set_label(&label);
            }
            vote.set_sensitive(!submitting.get() && action.is_some());
        }
    ));

    list.connect_row_activated(clone!(
        #[strong]
        selected,
        #[strong]
        refresh_vote,
        #[strong]
        announcer,
        move |list, row| {
            if !can_vote {
                return;
            }
            let Some(index) = usize::try_from(row.index())
                .ok()
                .and_then(|position| order.get(position))
                .and_then(|&index| i32::try_from(index).ok())
            else {
                return;
            };
            let now_chosen = {
                let mut chosen = selected.borrow_mut();
                if poll.allows_multiple_answers {
                    if !chosen.remove(&index) {
                        chosen.insert(index);
                    }
                } else {
                    chosen.clear();
                    chosen.insert(index);
                }
                refresh_checked_rows(list, &order, &chosen);
                chosen.contains(&index)
            };
            refresh_vote();
            let label = poll
                .options
                .get(index as usize)
                .map(|option| option.text.clone())
                .unwrap_or_else(|| t!("poll-answer-fallback"));
            let announcement = if now_chosen {
                t!("poll-selected", answer = label)
            } else {
                t!("poll-unselected", answer = label)
            };
            announcer.announce(Class::Info, &announcement);
        }
    ));

    vote.connect_clicked(clone!(
        #[strong]
        session,
        #[strong]
        selected,
        #[strong]
        submitting,
        #[strong]
        refresh_vote,
        #[strong]
        announcer,
        #[weak]
        window,
        move |button| {
            if submitting.replace(true) {
                return;
            }
            let option_ids: Vec<i32> = selected.borrow().iter().copied().collect();
            let retracting = option_ids.is_empty();
            button.set_sensitive(false);
            let button = button.clone();
            let session = session.clone();
            let submitting = Rc::clone(&submitting);
            let refresh_vote = Rc::clone(&refresh_vote);
            let announcer = announcer.clone();
            let window = window.clone();
            glib::spawn_future_local(async move {
                let result = session
                    .set_poll_answer(chat_id, message_id, &option_ids)
                    .await;
                submitting.set(false);
                match result {
                    Ok(()) => {
                        announcer.announce(
                            Class::Info,
                            &if retracting {
                                t!("poll-vote-retracted")
                            } else {
                                t!("poll-vote-submitted")
                            },
                        );
                        window.close();
                    }
                    Err(error) => {
                        let error = error.to_string();
                        announcer.announce(
                            Class::Urgent,
                            &if retracting {
                                t!("poll-retract-failed", error = error)
                            } else {
                                t!("poll-vote-failed", error = error)
                            },
                        );
                        refresh_vote();
                        button.grab_focus();
                    }
                }
            });
        }
    ));
    crate::widgets::close_on_click(&close, &window);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });

    focus::make_single_tab_stop(
        &list,
        {
            let vote = vote.clone();
            let close = close.clone();
            move || {
                Some(
                    if vote.is_visible() {
                        vote.clone()
                    } else {
                        close.clone()
                    }
                    .upcast(),
                )
            }
        },
        {
            let close = close.clone();
            move || Some(close.clone().upcast())
        },
    );
    focus::ignore_horizontal_arrows(&list);
    // Escape closes, as in every other dialog here. A plain `gtk::Window`
    // binds nothing to it, so without this the only way out was Tab to Close.
    focus::wire_escape(&window);
    window.present();
    focus::focus_list(&list);
}

/// What pressing the vote button would send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoteAction {
    /// The chosen answers.
    Vote,
    /// No answers at all, which `setPollAnswer` takes as withdrawing the vote.
    Retract,
}

/// The vote button's action for `chosen`, or `None` while `chosen` is the
/// answer the server already has — sending that again would change nothing.
fn vote_action(chosen: &BTreeSet<i32>, initial: &BTreeSet<i32>) -> Option<VoteAction> {
    if chosen == initial {
        None
    } else if chosen.is_empty() {
        Some(VoteAction::Retract)
    } else {
        Some(VoteAction::Vote)
    }
}

fn poll_status(poll: &Poll, can_vote: bool) -> String {
    let mut parts = vec![match &poll.kind {
        PollKind::Quiz { .. } => t!("poll-kind-quiz"),
        PollKind::Regular if poll.is_anonymous => t!("poll-kind-anonymous"),
        PollKind::Regular => t!("poll-kind-public"),
    }];
    parts.push(t!("poll-votes", count = poll.total_voter_count));
    if poll.is_closed {
        parts.push(t!("poll-final-results"));
    } else if !poll.vote_restriction.is_empty() {
        parts.push(poll.vote_restriction.clone());
    } else if !can_vote {
        parts.push(t!("poll-already-voted"));
    }
    parts.join(", ")
}

/// The narration of `poll.options[index]`. `index` must name one of the
/// poll's options — every caller walks `poll.options` itself — and one that
/// does not is a mistake in this file, not something a server can send.
fn option_label(poll: &Poll, index: usize, include_choice_text: bool) -> String {
    let option = &poll.options[index];
    let mut parts = vec![option.text.clone()];
    if poll.can_see_results || poll.is_closed || option.is_chosen {
        parts.push(t!("poll-option-percent", percent = option.vote_percentage));
        parts.push(t!("poll-votes", count = option.voter_count));
    }
    if option.is_chosen && include_choice_text {
        parts.push(t!("poll-your-choice"));
    }
    if let PollKind::Quiz {
        correct_option_ids, ..
    } = &poll.kind
    {
        if correct_option_ids.contains(&(index as i32)) {
            parts.push(t!("poll-correct-answer"));
        }
    }
    parts.join(", ")
}

fn set_checked(row: &gtk::ListBoxRow, checked: bool) {
    row.update_state(&[gtk::accessible::State::Checked(if checked {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
}

/// `order` is the option shown at each row, as the rows were built.
fn refresh_checked_rows(list: &gtk::ListBox, order: &[usize], selected: &BTreeSet<i32>) {
    for (position, &index) in order.iter().enumerate() {
        let (Ok(position), Ok(index)) = (i32::try_from(position), i32::try_from(index)) else {
            continue;
        };
        if let Some(row) = list.row_at_index(position) {
            set_checked(&row, selected.contains(&index));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::types::PollOption;

    fn poll() -> Poll {
        Poll {
            id: 1,
            question: "Tea?".into(),
            options: vec![PollOption {
                text: "Yes".into(),
                voter_count: 2,
                vote_percentage: 100,
                is_chosen: true,
                is_being_chosen: false,
            }],
            total_voter_count: 2,
            can_see_results: true,
            is_anonymous: true,
            allows_multiple_answers: false,
            allows_revoting: true,
            is_closed: false,
            vote_restriction: String::new(),
            kind: PollKind::Regular,
            option_order: Vec::new(),
        }
    }

    #[test]
    fn option_narration_includes_result_and_selection() {
        assert_eq!(
            option_label(&poll(), 0, true),
            "Yes, 100 percent, 2 votes, your choice"
        );
    }

    #[test]
    fn option_and_status_narration_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(option_label(&poll(), 0, true), "Yes, %100, 2 oy, seçiminiz");
            let mut closed = poll();
            closed.is_closed = true;
            closed.total_voter_count = 1;
            assert_eq!(
                poll_status(&closed, false),
                "Anonim anket, 1 oy, Kesin sonuçlar"
            );
        });
    }

    #[test]
    fn clearing_every_choice_is_offered_as_retracting_the_vote() {
        let set = |items: &[i32]| items.iter().copied().collect::<BTreeSet<_>>();
        // Unchanged: nothing to send.
        assert_eq!(vote_action(&set(&[0, 2]), &set(&[0, 2])), None);
        assert_eq!(vote_action(&set(&[]), &set(&[])), None);
        // A different answer is a vote.
        assert_eq!(
            vote_action(&set(&[1]), &set(&[0, 2])),
            Some(VoteAction::Vote)
        );
        assert_eq!(vote_action(&set(&[1]), &set(&[])), Some(VoteAction::Vote));
        // An empty one withdraws the vote, and has to say so.
        assert_eq!(
            vote_action(&set(&[]), &set(&[0])),
            Some(VoteAction::Retract)
        );
        assert_eq!(t!("poll-retract-vote"), "Retract vote");
        tg_i18n::with_language("tr", || {
            assert_eq!(t!("poll-retract-vote"), "Oyu geri çek");
        });
    }

    #[test]
    fn status_counts_one_vote_in_the_singular() {
        let mut one = poll();
        one.total_voter_count = 1;
        assert_eq!(
            poll_status(&one, false),
            "Anonymous poll, 1 vote, You already voted"
        );
    }
}
