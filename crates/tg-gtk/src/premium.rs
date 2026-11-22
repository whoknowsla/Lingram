//! The Telegram Premium window: whether the account has Premium, what it
//! unlocks, the limits it raises, and a button for each way to subscribe.
//!
//! Every row is one sentence — "Voice-to-text conversion. Read the
//! transcript of any incoming voice message." — so the window reads like a
//! list, by arrow. A subscription is bought through its payment link, which
//! leads to the invoice or bot that takes the payment; Lingram follows it as
//! it follows any Telegram link, and the checkout that comes next is the one
//! every invoice uses.
//!
//! The payment link is followed as the object Telegram gives, never as an
//! address: it is usually an autostart link to Telegram's Premium bot, which
//! has no address (TDLib refuses to write one).

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::links::TelegramLink;
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::widgets;

/// Opens the window. `open_link` follows a payment link.
pub(crate) fn present(
    parent: &gtk::Window,
    session: &Arc<Session>,
    announcer: &Announcer,
    open_link: Rc<dyn Fn(TelegramLink)>,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("premium-title"))
        .default_width(560)
        .default_height(640)
        .build();
    announcer.add_root(&window);
    crate::focus::wire_escape(&window);

    let content = widgets::dialog_content(12);
    let status = widgets::status_label(t!("premium-loading"));
    content.append(&status);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    scroller.set_child(Some(&body));
    content.append(&scroller);
    let buttons = widgets::button_row();
    let close = gtk::Button::with_label(&t!("common-close"));
    widgets::close_on_click(&close, &window);
    buttons.append(&close);
    content.append(&buttons);
    window.set_child(Some(&content));
    window.present();
    announcer.announce(Class::Info, &t!("premium-loading"));

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    glib::spawn_future_local(async move {
        let page = match session.premium_page().await {
            Ok(page) => page,
            Err(error) => {
                let text = t!("premium-failed", error = error.to_string());
                status.set_label(&text);
                announcer.announce(Class::Urgent, &text);
                close.grab_focus();
                return;
            }
        };
        let state = if page.is_premium {
            t!("premium-active")
        } else if page.state.trim().is_empty() {
            t!("premium-inactive")
        } else {
            page.state.clone()
        };
        status.set_label(&state);

        let features = section(&body, &t!("premium-features"));
        for kind in &page.features {
            if let Some(sentence) = tg_summary::premium_feature_sentence(kind) {
                widgets::append_labelled_row(&features, &sentence, &sentence, false);
            }
        }
        let limits = (!page.limits.is_empty()).then(|| {
            let limits = section(&body, &t!("premium-limits"));
            for limit in &page.limits {
                if let Some(sentence) = tg_summary::premium_limit_sentence(
                    &limit.kind,
                    limit.default_value,
                    limit.premium_value,
                ) {
                    widgets::append_labelled_row(&limits, &sentence, &sentence, false);
                }
            }
            limits
        });

        let mut first_button: Option<gtk::Button> = None;
        // One press at a time, whichever button: a second Enter, or a key
        // held down, would otherwise start two checkouts.
        let subscribing = Rc::new(std::cell::Cell::new(false));
        if !page.is_premium {
            for option in page.purchasable() {
                let label = tg_summary::premium_option_label(
                    option.month_count,
                    &tg_core::payment::format_amount(option.amount, &option.currency),
                    option.discount_percentage,
                );
                let button = gtk::Button::with_label(&label);
                button.add_css_class("suggested-action");
                let link = option.payment_link.clone();
                let session = Arc::clone(&session);
                let open_link = Rc::clone(&open_link);
                let window = window.downgrade();
                let subscribing = Rc::clone(&subscribing);
                button.connect_clicked(move |_| {
                    let Some(link) = link.clone() else { return };
                    if subscribing.replace(true) {
                        return;
                    }
                    let session = Arc::clone(&session);
                    let open_link = Rc::clone(&open_link);
                    let window = window.clone();
                    let subscribing = Rc::clone(&subscribing);
                    glib::spawn_future_local(async move {
                        // Telegram counts the press, as its apps do, before
                        // the link is followed; a refusal there stops nothing.
                        let _ = session.click_premium_subscription_button().await;
                        subscribing.set(false);
                        // Closed meanwhile: the user changed their mind, and
                        // the checkout is not opened behind their back.
                        let Some(window) = window.upgrade().filter(|window| window.is_visible())
                        else {
                            return;
                        };
                        window.close();
                        open_link(link);
                    });
                });
                body.append(&button);
                first_button.get_or_insert(button);
            }
            if first_button.is_none() {
                body.append(&widgets::status_label(t!("premium-not-purchasable")));
            }
        }
        // Each list is one tab stop: GTK's list box walks Tab row by row, and
        // these hold some thirty sentences. Tab goes features, limits, the
        // first subscribe button, on to Close; Shift+Tab comes back the same
        // way, and from the features wraps round to Close as GTK's own chain
        // would. Neighbours are held weakly (see `make_single_tab_stop`).
        let after_lists: gtk::Widget = match &first_button {
            Some(button) => button.clone().upcast(),
            None => close.clone().upcast(),
        };
        let row_of = |list: &glib::WeakRef<gtk::ListBox>| {
            list.upgrade()
                .map(|list| crate::focus::list_focus_widget(&list))
        };
        let features_weak = features.downgrade();
        let limits_weak = limits.as_ref().map(|limits| limits.downgrade());
        let after_weak = after_lists.downgrade();
        crate::focus::make_single_tab_stop(
            &features,
            {
                let limits_weak = limits_weak.clone();
                let after_weak = after_weak.clone();
                move || match &limits_weak {
                    Some(limits) => row_of(limits),
                    None => after_weak.upgrade(),
                }
            },
            {
                let close = close.downgrade();
                move || close.upgrade().map(|close| close.upcast())
            },
        );
        if let Some(limits) = &limits {
            crate::focus::make_single_tab_stop(
                limits,
                move || after_weak.upgrade(),
                move || row_of(&features_weak),
            );
        }
        announcer.announce(Class::Info, &t!("premium-loaded", state = state.as_str()));
        match first_button {
            Some(button) => {
                button.grab_focus();
            }
            None => {
                crate::focus::focus_list(&features);
            }
        }
    });
}

/// A heading and the list it names.
fn section(body: &gtk::Box, heading: &str) -> gtk::ListBox {
    let label = gtk::Label::builder()
        .label(heading)
        .xalign(0.0)
        .css_classes(["heading"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["boxed-list"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label(heading)]);
    body.append(&label);
    body.append(&list);
    list
}
