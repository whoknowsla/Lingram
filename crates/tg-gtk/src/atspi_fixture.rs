//! Deterministic, account-free widget tree for automated AT-SPI assertions.
//!
//! This is entered whenever `LINGRAM_ATSPI_FIXTURE` is set, to any value —
//! `main.rs` tests only that it is present, and `scripts/check_atspi.py` sets
//! it to `1` — so ordinary startup, which leaves it unset, never reaches it.
//! It is compiled into every build, release included; that variable is the
//! only way in. It deliberately contains no TDLib client and performs no
//! network I/O, which makes accessibility checks repeatable in CI.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use gtk::gio;

use tg_core::types::{Chat, ChatKind, FormattedText, Message, MessageContent, SendingState};

use crate::{focus, media, payment, style};

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("dev.lingram.Lingram.AtspiFixture")
        .build();
    app.connect_activate(build);
    app.run_with_args::<&str>(&[])
}

fn build(app: &adw::Application) {
    style::install();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Lingram Accessibility Fixture")
        .default_width(900)
        .default_height(950)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 18);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 8);
    // The real navigation control, filled by the real menu builder, so the
    // states its entries publish are the ones the running app publishes.
    let navigation_menu = gio::Menu::new();
    crate::app::fill_navigation_menu(
        &navigation_menu,
        &[
            tg_core::accounts::AccountRecord {
                id: 0,
                user_id: 1,
                name: "Ada".to_owned(),
                phone: String::new(),
            },
            tg_core::accounts::AccountRecord {
                id: 1,
                user_id: 2,
                name: "Grace".to_owned(),
                phone: String::new(),
            },
        ],
        true,
    );
    let navigation = crate::app::navigation_button(&navigation_menu);
    // Opened and shut once, on purpose. `GtkMenuButton` builds its popover
    // lazily, so the button carries no expandable state until the menu has
    // been used — which means a fixture that never opens it cannot catch the
    // stray "collapsed" that state produces. After this the popover exists
    // and is closed, which is the state the button spends its life in.
    //
    // The window's description says when that is: the check waits for it
    // rather than for a guess at how long the round trip takes. Each step
    // waits for the one before it to have happened, not for a time: the menu
    // is opened once the button is on screen, shut once it has really been
    // shown, and only its `closed` says "settled" — a loaded runner on which
    // the menu never opened leaves the fixture unsettled, and the check
    // fails saying so, rather than passing over a state that was never made.
    {
        let round_trip = Rc::new(Cell::new(false));
        match navigation.popover() {
            Some(popover) => {
                popover.connect_map({
                    let round_trip = Rc::clone(&round_trip);
                    move |popover| {
                        if !round_trip.get() {
                            return;
                        }
                        let popover = popover.downgrade();
                        glib::idle_add_local_once(move || {
                            if let Some(popover) = popover.upgrade() {
                                popover.popdown();
                            }
                        });
                    }
                });
                let window = window.downgrade();
                popover.connect_closed({
                    let round_trip = Rc::clone(&round_trip);
                    move |_| {
                        if !round_trip.replace(false) {
                            return;
                        }
                        if let Some(window) = window.upgrade() {
                            window.upcast_ref::<gtk::Widget>().update_property(&[
                                gtk::accessible::Property::Description(FIXTURE_SETTLED),
                            ]);
                        }
                    }
                });
            }
            None => tracing::error!(
                "the navigation button has no menu to open, so the fixture never settles"
            ),
        }
        let opened = Cell::new(false);
        navigation.connect_map(move |navigation| {
            if opened.replace(true) {
                return;
            }
            round_trip.set(true);
            // After the map, once the button has its place to point from.
            let navigation = navigation.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(navigation) = navigation.upgrade() {
                    navigation.popup();
                }
            });
        });
    }
    let search = gtk::Entry::builder()
        .placeholder_text("Search")
        .css_classes(["sidebar-search"])
        .build();
    search.update_property(&[gtk::accessible::Property::Label("Search chats")]);
    let chats = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar", "chat-list"])
        .build();
    chats.update_property(&[
        gtk::accessible::Property::Label("Chat list"),
        gtk::accessible::Property::Description(
            "Use Up and Down to move between chats. Tab leaves the list",
        ),
    ]);
    // Both halves come from the real chat-list row builders: the name is the
    // narration the list speaks, and the avatar, badges and icons it adds are
    // checked to stay out of the tree. One fixed instant for every relative
    // time, at local noon so the clock reads the same in every time zone.
    let now = tg_core::localtime::midday_of(FIXTURE_DAY);
    let alice = fixture_chat(
        5,
        ChatKind::Private { user_id: 5 },
        "Alice",
        "Hello from the accessibility fixture",
        2,
        now,
    );
    let alice_facts = tg_summary::ChatRowFacts {
        is_online: true,
        ..Default::default()
    };
    chats.append(&chat_row(&alice, &alice_facts, now));
    // Complete when it is made: a supergroup with its id, muted and marked
    // unread, rather than an ordinary chat patched into one afterwards.
    let group = Chat {
        supergroup_id: 42,
        is_muted: true,
        is_marked_as_unread: true,
        ..fixture_chat(
            -1_000_000_000_042,
            ChatKind::Supergroup { is_channel: false },
            "Study Group",
            "See you at six",
            0,
            now,
        )
    };
    let group_facts = tg_summary::ChatRowFacts {
        last_sender_name: "Grace".to_owned(),
        ..Default::default()
    };
    chats.append(&chat_row(&group, &group_facts, now));
    sidebar.append(&navigation);
    sidebar.append(&search);
    sidebar.append(&chats);
    sidebar.set_size_request(300, -1);

    let conversation = gtk::Box::new(gtk::Orientation::Vertical, 8);
    conversation.set_hexpand(true);
    conversation.add_css_class("conversation");
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    header.add_css_class("conversation-header");
    let profile = gtk::Button::builder()
        .child(&style::avatar(
            "Alice",
            40,
            tg_core::appearance::peer_color(5),
        ))
        .css_classes(["flat", "avatar-button"])
        .build();
    profile.update_property(&[gtk::accessible::Property::Label("Alice profile photo")]);
    let title = named_button("Alice", "Alice, Online");
    title.set_hexpand(true);
    title.add_css_class("flat");
    title.add_css_class("title-button");
    let message_search = gtk::Button::builder().css_classes(["flat"]).build();
    style::icon_button(&message_search, &["system-search-symbolic"], "Search");
    message_search.update_property(&[
        gtk::accessible::Property::Label("Search messages"),
        gtk::accessible::Property::Description("Keyboard shortcut Ctrl+F"),
    ]);
    header.append(&profile);
    header.append(&title);
    header.append(&message_search);
    conversation.append(&header);

    let history = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["history"])
        .build();
    history.update_property(&[
        gtk::accessible::Property::Label("Message history"),
        gtk::accessible::Property::Description(
            "Use Up and Down to read messages. Tab leaves the history",
        ),
    ]);
    crate::chat_view::accessibility_fixture_history(
        &history,
        "Press C to open this post's comments. Menu or Shift F10 also lists Open comments.",
    );
    let history_scroller = gtk::ScrolledWindow::builder()
        .child(&history)
        .focusable(false)
        .vexpand(true)
        .min_content_height(260)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .css_classes(["history-view"])
        .build();
    conversation.append(&history_scroller);

    let poll_heading = gtk::Label::builder()
        .label("Poll: Tea?")
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    let poll = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    poll.update_property(&[
        gtk::accessible::Property::Label("Poll answers"),
        gtk::accessible::Property::Description(
            "Use Up and Down, Enter or Space to choose, then Tab to Vote",
        ),
    ]);
    poll.append(&poll_row("Yes, 67 percent", true));
    poll.append(&poll_row("No, 33 percent", false));
    let vote = gtk::Button::with_label("Vote");
    vote.update_property(&[gtk::accessible::Property::Label("Vote")]);
    conversation.append(&poll_heading);
    conversation.append(&poll);
    conversation.append(&vote);

    let payment_heading = gtk::Label::builder()
        .label("Secure checkout fixture")
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    conversation.append(&payment_heading);
    // The auto-delete chooser out of the New Group window, built through the
    // very helper that window uses. It is here because a `GtkDropDown` is
    // the only expandable thing on that form: Orca appends "collapsed" to
    // any expandable object (`generator.py` `_generate_state_expanded`), so
    // if this control ever loses its own name the user hears the *window's*
    // name plus "collapsed" instead.
    conversation.append(&crate::chat_create::labelled(
        "Auto-delete messages",
        &gtk::DropDown::builder()
            .model(&gtk::StringList::new(&["Off", "1 day", "1 week"]))
            .selected(0)
            .build(),
        "How long after sending a message is deleted for everyone.",
    ));
    conversation.append(&payment::accessibility_fixture());
    conversation.append(&media::accessibility_fixture());

    let composer_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    composer_bar.add_css_class("composer");
    let attach = gtk::Button::builder().css_classes(["flat"]).build();
    style::icon_button(&attach, &["mail-attachment-symbolic"], "Attach");
    attach.update_property(&[
        gtk::accessible::Property::Label("Attach"),
        gtk::accessible::Property::HasPopup(true),
    ]);
    let emoji = gtk::Button::builder().css_classes(["flat"]).build();
    style::icon_button(&emoji, &["face-smile-symbolic"], "Emoji");
    emoji.update_property(&[
        gtk::accessible::Property::Label("Emoji picker"),
        gtk::accessible::Property::Description(
            "Opens categorized emoji. Control Shift E opens it. Control Left and Control Right switch categories",
        ),
        gtk::accessible::Property::HasPopup(true),
    ]);
    let composer = gtk::TextView::new();
    composer.update_property(&[
        gtk::accessible::Property::Label("Message"),
        gtk::accessible::Property::Description("Type a message"),
        gtk::accessible::Property::MultiLine(true),
    ]);
    let composer_field = gtk::Frame::builder()
        .child(&composer)
        .hexpand(true)
        .css_classes(["composer-field"])
        .build();
    let record = gtk::Button::builder()
        .css_classes(["suggested-action"])
        .valign(gtk::Align::Center)
        .build();
    style::icon_button(
        &record,
        &["audio-input-microphone-symbolic"],
        "Record voice message",
    );
    record.update_property(&[gtk::accessible::Property::Label("Record voice message")]);
    composer_bar.append(&attach);
    composer_bar.append(&emoji);
    composer_bar.append(&composer_field);
    composer_bar.append(&record);
    conversation.append(&composer_bar);
    // What a chat that cannot be written in shows in that bar's place, from
    // the real builder. Never both at once in the running app; both here, so
    // that each is checked.
    conversation.append(&crate::chat_view::accessibility_fixture_restriction());
    root.append(&sidebar);
    root.append(&conversation);

    // Settings > Keyboard shortcuts from the real builder: the category list
    // on one view and the message-history page on another, so both kinds of
    // row are in the tree at once. The preferences are held in memory only:
    // every run starts from the defaults, and a binding changed through these
    // views is never written anywhere for the next run to find.
    let shortcuts_env = crate::settings::ShortcutsEnv {
        prefs: crate::prefs::Prefs::in_memory(),
        announcer: crate::announcer::Announcer::new(&window),
        window: window.clone().upcast(),
    };
    let shortcut_pages = gtk::Box::new(gtk::Orientation::Vertical, 8);
    shortcut_pages.set_size_request(320, -1);
    shortcut_pages.append(&crate::settings::categories_fixture());
    shortcut_pages.append(&crate::settings::language_fixture());
    shortcut_pages.append(&crate::settings::time_format_fixture());
    shortcut_pages.append(&crate::contacts::accessibility_fixture());
    shortcut_pages.append(&crate::settings::privacy_fixture());
    for open in [None, Some(tg_core::shortcuts::Category::History)] {
        let view = crate::settings::shortcuts_fixture(&shortcuts_env, open);
        view.set_vexpand(true);
        shortcut_pages.append(&view);
    }
    root.append(&shortcut_pages);

    // Account surfaces remain parented in production and GtkStack maps only
    // the active one. Keep a named focusable control on an inactive fixture
    // surface so the AT-SPI check proves it does not leak into the tree.
    let background = gtk::Box::new(gtk::Orientation::Vertical, 0);
    background.append(&gtk::Button::with_label("Background account control"));
    let surfaces = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::None)
        .build();
    surfaces.add_named(&root, Some("active-account"));
    surfaces.add_named(&background, Some("background-account"));
    surfaces.set_visible_child_name("active-account");
    window.set_content(Some(&surfaces));

    focus::make_single_tab_stop(
        &chats,
        {
            let profile = profile.clone();
            move || Some(profile.clone().upcast())
        },
        {
            let search = search.clone();
            move || Some(search.clone().upcast())
        },
    );
    // Each list's Tab neighbour is the other list, so they name each other
    // weakly: two strong ones are a cycle that keeps both alive.
    focus::make_single_tab_stop(
        &history,
        {
            let poll = poll.downgrade();
            move || poll.upgrade().map(|poll| focus::list_focus_widget(&poll))
        },
        {
            let message_search = message_search.clone();
            move || Some(message_search.clone().upcast())
        },
    );
    focus::make_single_tab_stop(
        &poll,
        {
            let vote = vote.clone();
            move || Some(vote.clone().upcast())
        },
        {
            let history = history.downgrade();
            move || {
                history
                    .upgrade()
                    .map(|history| focus::list_focus_widget(&history))
            }
        },
    );

    window.present();
    search.grab_focus();
}

/// The day every relative time in the fixture is measured on: any fixed day
/// will do, so the narration is the same on every run.
const FIXTURE_DAY: i64 = 20_000;

/// The window's description once the start-up menu round trip is over; the
/// AT-SPI check waits for it (`scripts/check_atspi.py`, `settle`).
const FIXTURE_SETTLED: &str = "Fixture settled";

/// A chat-list row as the real list builds it: the narration the list speaks
/// as its one accessible name, and the real row's picture as its child.
fn chat_row(chat: &Chat, facts: &tg_summary::ChatRowFacts, now: i64) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    row.update_property(&[gtk::accessible::Property::Label(
        &tg_summary::chat_row_label(chat, facts, now),
    )]);
    row.set_child(Some(&crate::chat_list::row_content(chat, facts, now)));
    row
}

/// A chat whose last message arrived ten minutes before `now`.
fn fixture_chat(id: i64, kind: ChatKind, title: &str, last: &str, unread: i64, now: i64) -> Chat {
    Chat {
        action_bar: None,
        id,
        kind,
        supergroup_id: 0,
        basic_group_id: 0,
        title: title.to_owned(),
        photo: None,
        permissions: Default::default(),
        positions: Vec::new(),
        last_message: Some(Message {
            id: 1,
            chat_id: id,
            sender_user_id: Some(7),
            sender_chat_id: None,
            via_bot_user_id: None,
            date: now - 600,
            edit_date: 0,
            is_outgoing: false,
            is_channel_post: false,
            is_pinned: false,
            topic: None,
            reply_info: None,
            reply_to: None,
            sending_state: SendingState::Sent,
            content: MessageContent::Text(FormattedText::plain(last)),
            is_service: false,
            content_type: "messageText".into(),
            forward_origin: None,
            reactions: Vec::new(),
            reply_markup: Default::default(),
        }),
        draft: None,
        unread_count: unread,
        unread_mention_count: 0,
        unread_reaction_count: 0,
        last_read_inbox_message_id: 0,
        last_read_outbox_message_id: 0,
        is_marked_as_unread: false,
        is_muted: false,
        mute_setting: Default::default(),
        online_member_count: 0,
        message_auto_delete_time: 0,
        can_be_deleted_only_for_self: false,
        can_be_deleted_for_all_users: false,
        video_chat: None,
        block_list: None,
        can_be_reported: false,
        view_as_topics: false,
    }
}

fn named_button(visible: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    let visual = gtk::Label::builder()
        .label(visible)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    button.set_child(Some(&visual));
    button
}

fn poll_row(name: &str, checked: bool) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::builder()
        .accessible_role(gtk::AccessibleRole::Radio)
        .build();
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    row.update_state(&[gtk::accessible::State::Checked(if checked {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
    let visual = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    row.set_child(Some(&visual));
    row
}
