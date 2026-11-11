//! Handing an address from a web page to the desktop's browser.
//!
//! A web page in Lingram never opens a second window. An address it sends
//! outside goes through the same rule as a link in a message
//! (`tg_core::launch::uri_policy`): web, mail and phone addresses open, and
//! anything else is named whole in a question first, with Cancel the
//! default.

use adw::prelude::*;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};

pub(crate) fn open_outside(parent: &gtk::Window, announcer: &Announcer, uri: &str) {
    match tg_core::launch::uri_policy(uri) {
        tg_core::launch::UriPolicy::Open(uri) => launch(parent, announcer, uri),
        tg_core::launch::UriPolicy::Confirm(uri) => {
            let dialog = adw::AlertDialog::new(
                Some(&tg_summary::open_uri_question(&uri)),
                Some(&tg_summary::open_uri_detail(&uri)),
            );
            dialog.add_responses(&[
                ("cancel", t!("common-cancel").as_str()),
                ("open", t!("common-open").as_str()),
            ]);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            dialog.set_response_appearance("open", adw::ResponseAppearance::Destructive);
            let parent = parent.clone();
            let announcer = announcer.clone();
            glib::spawn_future_local(async move {
                if dialog.choose_future(Some(&parent)).await == "open" {
                    launch(&parent, &announcer, uri);
                }
            });
        }
    }
}

fn launch(parent: &gtk::Window, announcer: &Announcer, uri: String) {
    let announcer = announcer.clone();
    let host = tg_core::links::link_host(&uri);
    gtk::UriLauncher::new(&uri).launch(Some(parent), gtk::gio::Cancellable::NONE, move |result| {
        match result {
            Ok(()) => announcer.announce(
                Class::Info,
                &t!("chat-view-link-opened", host = host.as_str()),
            ),
            Err(error) => announcer.announce(
                Class::Urgent,
                &t!("chat-view-link-open-failed", error = error.to_string()),
            ),
        }
    });
}
