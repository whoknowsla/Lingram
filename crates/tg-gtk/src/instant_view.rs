//! Reading an article's Instant View in Lingram.
//!
//! TDLib gives the article as page blocks; `tg_core::instant_view` renders
//! them into plain HTML with headings, lists and tables, and the web window
//! shows it with no script at all, under a policy that loads nothing but
//! pictures. Orca's browse mode then moves through it as through any page.
//! A link in the article leaves the window through Lingram's link rules.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tg_core::web::WebPurpose;
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::web_window::{WeakWebWindow, WebWindow, WebWindowConfig};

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
            // TDLib answers 404 for a page without one.
            Ok(_) | Err(tg_core::TdError::Api { code: 404, .. }) => {
                announcer.announce(Class::Info, &t!("instant-view-none"));
                open_link(fallback);
                return;
            }
            // Not the same as an article without one: nothing about the
            // page is known, and the request's failure is said as such.
            Err(error) => {
                announcer.announce(
                    Class::Urgent,
                    &t!("instant-view-failed", error = error.to_string()),
                );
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
        // A Telegram link opens a chat in the main window, which the modal
        // article would hide and keep the keyboard from: the article closes
        // first, outside the engine's own navigation signal.
        let handle: Rc<RefCell<Option<WeakWebWindow>>> = Rc::new(RefCell::new(None));
        let follow_telegram_link: Rc<dyn Fn(String)> = Rc::new({
            let handle = Rc::clone(&handle);
            let open_link = Rc::clone(&open_link);
            move |link: String| {
                let handle = Rc::clone(&handle);
                let open_link = Rc::clone(&open_link);
                glib::idle_add_local_once(move || {
                    if let Some(window) = handle.borrow().as_ref().and_then(|weak| weak.upgrade()) {
                        window.close();
                    }
                    open_link(link);
                });
            }
        });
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
                on_telegram_link: follow_telegram_link,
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
        *handle.borrow_mut() = Some(window.weak());
        window.load_html(&article.html, "about:blank");
    });
}
