//! Reading an article's Instant View in Lingram.
//!
//! TDLib gives the article as page blocks; `tg_core::instant_view` renders
//! them into plain HTML with headings, lists and tables, and the web window
//! shows it with no script at all, under a policy that loads nothing but
//! pictures. Orca's browse mode then moves through it as through any page.
//! A link in the article leaves the window through Lingram's link rules.

use std::rc::Rc;
use std::sync::Arc;

use tg_core::web::WebPurpose;
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::web_window::{WebWindow, WebWindowConfig};

/// Opens `url`'s article. When it has no Instant View, `fallback_url` — or
/// the article itself — is opened through `open_link` instead.
pub(crate) fn open(
    parent: &gtk::Window,
    session: &Arc<Session>,
    announcer: &Announcer,
    url: String,
    fallback_url: String,
    open_link: Rc<dyn Fn(String)>,
) {
    let parent = parent.clone();
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    announcer.announce(Class::Info, &t!("instant-view-loading"));
    glib::spawn_future_local(async move {
        let fallback = if fallback_url.is_empty() {
            url.clone()
        } else {
            fallback_url
        };
        let view = match session.instant_view(&url).await {
            Ok(view)
                if view["blocks"]
                    .as_array()
                    .is_some_and(|blocks| !blocks.is_empty()) =>
            {
                view
            }
            _ => {
                announcer.announce(Class::Info, &t!("instant-view-none"));
                open_link(fallback);
                return;
            }
        };
        let host = tg_core::web::host_of(&url).unwrap_or_default();
        let purpose = WebPurpose::InstantView;
        let article = tg_core::instant_view::render(
            &view,
            &host,
            purpose.content_security_policy().unwrap_or(""),
        );
        let window = match WebWindow::open(
            &parent,
            &announcer,
            WebWindowConfig {
                purpose,
                heading: if article.title.trim().is_empty() {
                    t!("instant-view-heading")
                } else {
                    article.title.clone()
                },
                on_telegram_link: Rc::clone(&open_link),
                on_bridge: None,
            },
        ) {
            Ok(window) => window,
            Err(error) => {
                announcer.announce(Class::Urgent, &error);
                open_link(fallback);
                return;
            }
        };
        window.load_html(&article.html, "about:blank");
    });
}
