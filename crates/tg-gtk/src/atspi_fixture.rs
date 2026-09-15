//! Deterministic, account-free widget tree for automated AT-SPI assertions.
//!
//! This is entered only with `LINGRAM_ATSPI_FIXTURE=1`; production startup
//! never reaches it. It deliberately contains no TDLib client and performs no
//! network I/O, which makes accessibility checks repeatable in CI.

use adw::prelude::*;

use gtk::gio;

use crate::{focus, media, payment};

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("dev.lingram.Lingram.AtspiFixture")
        .build();
    app.connect_activate(build);
    app.run_with_args::<&str>(&[])
}

fn build(app: &adw::Application) {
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
    let navigation = gtk::MenuButton::builder()
        .label("Navigation menu")
        .menu_model(&navigation_menu)
        .build();
    navigation.update_property(&[gtk::accessible::Property::Label("Navigation menu")]);
    // Opened and shut once, on purpose. `GtkMenuButton` builds its popover
    // lazily, so the button carries no expandable state until the menu has
    // been used — which means a fixture that never opens it cannot catch the
    // stray "collapsed" that state produces. After this the popover exists
    // and is closed, which is the state the button spends its life in.
    {
        let navigation = navigation.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            navigation.popup();
            glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                navigation.popdown();
            });
        });
    }
    let search = gtk::Entry::builder().placeholder_text("Search").build();
    search.update_property(&[gtk::accessible::Property::Label("Search chats")]);
    let chats = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    chats.update_property(&[
        gtk::accessible::Property::Label("Chat list"),
        gtk::accessible::Property::Description(
            "Use Up and Down to move between chats. Tab leaves the list",
        ),
    ]);
    chats.append(&named_row(
        "Alice, Online, Hello from the accessibility fixture, 2 unread",
    ));
    chats.append(&named_row("Study Group, 12 members, 3 online"));
    sidebar.append(&navigation);
    sidebar.append(&search);
    sidebar.append(&chats);
    sidebar.set_size_request(300, -1);

    let conversation = gtk::Box::new(gtk::Orientation::Vertical, 8);
    conversation.set_hexpand(true);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let profile = named_button("Profile photo", "Alice profile photo");
    let title = named_button("Alice", "Alice, Online");
    let message_search = gtk::Button::with_label("Search messages");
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
        .build();
    history.update_property(&[
        gtk::accessible::Property::Label("Message history"),
        gtk::accessible::Property::Description(
            "Use Up and Down to read messages. Tab leaves the history",
        ),
    ]);
    history.append(&separator_row("Today"));
    history.append(&named_row("Alice, 10:15, This is a short message"));
    history.append(&separator_row("Unread messages"));
    history.append(&named_row(
        "You, 10:16, A long message can be opened in the read-only message text dialog",
    ));
    history.append(&named_row_with_description(
        "News Channel, 10:17, Release notes, Leave a comment",
        "Press C to open this post's comments. Menu or Shift F10 also lists Open comments.",
    ));
    let history_scroller = gtk::ScrolledWindow::builder()
        .child(&history)
        .focusable(false)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    conversation.append(&history_scroller);

    let poll_heading = gtk::Label::builder()
        .label("Poll: Tea?")
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    let poll = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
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
    let attach = gtk::Button::with_label("Attach");
    attach.update_property(&[
        gtk::accessible::Property::Label("Attach"),
        gtk::accessible::Property::HasPopup(true),
    ]);
    let emoji_visual = gtk::Label::builder()
        .label("Emoji")
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let emoji = gtk::Button::builder().child(&emoji_visual).build();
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
    composer.set_hexpand(true);
    composer_bar.append(&attach);
    composer_bar.append(&emoji);
    composer_bar.append(&composer);
    conversation.append(&composer_bar);
    root.append(&sidebar);
    root.append(&conversation);

    // Settings > Keyboard shortcuts from the real builder: the category list
    // on one view and the message-history page on another, so both kinds of
    // row are in the tree at once. The preferences come from a directory
    // that is only ever read, so the fixture sees the defaults and writes
    // nothing.
    let shortcuts_env = crate::settings::ShortcutsEnv {
        prefs: crate::prefs::Prefs::load(std::env::temp_dir().join("lingram-atspi-fixture")),
        announcer: crate::announcer::Announcer::new(&window),
        window: window.clone().upcast(),
    };
    let shortcut_pages = gtk::Box::new(gtk::Orientation::Vertical, 8);
    shortcut_pages.set_size_request(320, -1);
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
    focus::make_single_tab_stop(
        &history,
        {
            let poll = poll.clone();
            move || Some(focus::list_focus_widget(&poll))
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
            let history = history.clone();
            move || Some(focus::list_focus_widget(&history))
        },
    );

    window.present();
    search.grab_focus();
}

fn named_row(name: &str) -> gtk::ListBoxRow {
    named_row_with_description(name, "")
}

fn named_row_with_description(name: &str, description: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    row.update_property(&[
        gtk::accessible::Property::Label(name),
        gtk::accessible::Property::Description(description),
    ]);
    let visual = gtk::Label::builder()
        .label(name)
        .wrap(true)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    row.set_child(Some(&visual));
    row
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

fn separator_row(name: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .accessible_role(gtk::AccessibleRole::Separator)
        .build();
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    let visual = gtk::Label::builder()
        .label(name)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    row.set_child(Some(&visual));
    row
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
