//! Devices, websites and proxies — everywhere this account reaches from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::ActiveSession;
use tg_i18n::t;

use super::dialogs;
use super::{
    action_row, button_row, category, on_open, options_with, read_failed, run_and_reload,
    set_choices, Ctx, DynamicRows, Generation, Serial, WeakCategory,
};
use crate::announcer::Class;

/// Telegram's own choices for "log out devices that have been idle this
/// long", in days.
const TTL_OPTIONS: [i64; 4] = [7, 30, 90, 183];

/// How an idle limit is offered: Telegram's four by name, and any other the
/// server holds — another client can set anything from 1 to 366 days — as
/// the number of days it is.
fn ttl_label(days: i64) -> String {
    match days {
        7 => t!("settings-devices-ttl-week"),
        30 => t!("settings-devices-ttl-month"),
        90 => t!("settings-devices-ttl-three-months"),
        183 => t!("settings-devices-ttl-six-months"),
        days => t!("settings-devices-ttl-days", count = days),
    }
}

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "devices-and-connections",
        &t!("settings-devices-title"),
        &t!("settings-devices-subtitle"),
    )
    .with_icon(&["computer-symbolic", "phone-symbolic"], 1);
    let category = row.downgrade();

    let (all_row, terminate_all) = super::destructive_button_row(
        &t!("settings-devices-other"),
        &t!("common-reading"),
        &t!("settings-devices-log-out-others"),
    );
    row.add_row(&all_row);
    terminate_all.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        move |_| {
            let ctx = Rc::clone(&ctx);
            let category = category.clone();
            glib::spawn_future_local(async move {
                if super::confirm(
                    &ctx,
                    &t!("settings-devices-log-out-others-heading"),
                    &t!("settings-devices-log-out-others-body"),
                    &t!("settings-devices-log-out"),
                )
                .await
                {
                    let ctx2 = Rc::clone(&ctx);
                    run_and_reload(
                        &ctx,
                        &category,
                        None,
                        t!("settings-devices-others-logged-out"),
                        async move { ctx2.session.terminate_other_sessions().await },
                    );
                }
            });
        }
    ));

    // Drawn with Telegram's four, and not answerable until the server's own
    // value is read: a chooser showing "1 month" over an account set to a
    // week would write the month the first time anyone confirmed it.
    let ttl_options = Rc::new(RefCell::new(TTL_OPTIONS.to_vec()));
    let ttl_labels: Vec<String> = TTL_OPTIONS.iter().map(|days| ttl_label(*days)).collect();
    let ttl_labels: Vec<&str> = ttl_labels.iter().map(String::as_str).collect();
    let (ttl_row, ttl) = super::choice_row(
        &t!("settings-devices-ttl"),
        &t!("settings-devices-ttl-subtitle"),
        &ttl_labels,
        1,
    );
    ttl.set_sensitive(false);
    row.add_row(ttl_row.widget());
    // Moves with every choice the user makes. A read that went out before
    // one must not draw the limit it read over the one just chosen: the
    // chooser stays usable through later reloads, and the older answer can
    // land after the newer write.
    let ttl_edits = Generation::default();
    // The limit's writes, and the reads that carry it, one at a time: a read
    // sent while a write was out could be answered from before that write
    // and put the old limit back over the one just chosen, and two quick
    // choices could land in either order.
    let ttl_queue = Serial::default();
    // Set when a refused limit is being put back: if that read fails too,
    // the chooser still shows the refused limit, and only its caption would
    // say so, so the failure is announced (invariant 134).
    let ttl_recovering = Rc::new(Cell::new(false));
    ttl.connect_selected_notify(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        #[strong]
        ttl_options,
        #[strong]
        ttl_edits,
        #[strong]
        ttl_queue,
        #[strong]
        ttl_recovering,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(days) = ttl_options.borrow().get(combo.selected() as usize).copied() else {
                return;
            };
            ttl_edits.advance();
            let ctx = Rc::clone(&ctx);
            let category = category.clone();
            let ttl_recovering = Rc::clone(&ttl_recovering);
            ttl_queue.push(async move {
                match ctx.session.set_inactive_session_ttl(days).await {
                    Ok(()) => ctx
                        .announcer
                        .announce(Class::Info, &t!("settings-devices-ttl-updated")),
                    Err(error) => {
                        tracing::warn!(%error, "idle limit write failed");
                        ctx.announcer.announce(
                            Class::Urgent,
                            &t!("common-error-detail", error = error.to_string()),
                        );
                        // Back to the limit the server still holds.
                        ttl_recovering.set(true);
                        super::reload_category(&category);
                    }
                }
            });
        }
    ));

    let device_rows = Rc::new(DynamicRows::default());

    // -- Websites ----------------------------------------------------------
    let (websites_header, disconnect_all) = super::destructive_button_row(
        &t!("settings-devices-websites"),
        &t!("common-reading"),
        &t!("settings-devices-disconnect-all"),
    );
    row.add_row(&websites_header);
    let website_rows = Rc::new(DynamicRows::default());
    // Every website at once, and none of them can be brought back from
    // here: asked first, as logging out the other devices is.
    disconnect_all.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        move |_| {
            let ctx = Rc::clone(&ctx);
            let category = category.clone();
            glib::spawn_future_local(async move {
                if super::confirm(
                    &ctx,
                    &t!("settings-devices-disconnect-all-heading"),
                    &t!("settings-devices-disconnect-all-body"),
                    &t!("settings-devices-disconnect-all"),
                )
                .await
                {
                    let ctx2 = Rc::clone(&ctx);
                    run_and_reload(
                        &ctx,
                        &category,
                        None,
                        t!("settings-devices-websites-disconnected"),
                        async move { ctx2.session.disconnect_all_websites().await },
                    );
                }
            });
        }
    ));

    // -- Proxies -----------------------------------------------------------
    let (proxy_header, add_proxy) = button_row(
        &t!("settings-devices-proxies"),
        &t!("common-reading"),
        &t!("settings-devices-add-proxy"),
    );
    row.add_row(&proxy_header);
    let (direct_row, direct) = button_row(
        &t!("settings-devices-direct"),
        &t!("settings-devices-direct-subtitle"),
        &t!("settings-devices-direct-button"),
    );
    row.add_row(&direct_row);
    // Every proxy at once. Their addresses and sign-in details go with them
    // and nothing here brings them back, so it is asked first, as removing
    // one is. Offered only while there is a proxy to remove.
    let (remove_all_row, remove_all) = super::destructive_button_row(
        &t!("settings-devices-remove-all-proxies"),
        &t!("settings-devices-remove-all-proxies-subtitle"),
        &t!("settings-devices-remove-all-proxies-button"),
    );
    remove_all.set_sensitive(false);
    row.add_row(&remove_all_row);
    remove_all.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        #[weak]
        proxy_header,
        move |_| {
            let ctx = Rc::clone(&ctx);
            let category = category.clone();
            let landing: gtk::Widget = proxy_header.clone().upcast();
            glib::spawn_future_local(async move {
                if !super::confirm(
                    &ctx,
                    &t!("settings-devices-remove-all-proxies-heading"),
                    &t!("settings-devices-remove-all-proxies-body"),
                    &t!("settings-devices-remove-all-proxies-button"),
                )
                .await
                {
                    return;
                }
                match ctx.session.remove_all_proxies().await {
                    Ok(removal) => {
                        // The rows it removed are about to go; the header
                        // stays.
                        landing.grab_focus();
                        let class = if removal.is_partial() {
                            Class::Urgent
                        } else {
                            Class::Info
                        };
                        ctx.announcer.announce(class, &removal.sentence());
                    }
                    Err(error) => {
                        tracing::warn!(%error, "removing every proxy failed");
                        ctx.announcer.announce(
                            Class::Urgent,
                            &t!("common-error-detail", error = error.to_string()),
                        );
                    }
                }
                // Whatever it came to, the list shows what the server holds.
                super::reload_category(&category);
            });
        }
    ));
    let proxy_rows = Rc::new(DynamicRows::default());
    direct.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run_and_reload(
                &ctx,
                &category,
                None,
                t!("settings-devices-connecting-directly"),
                async move { ctx2.session.disable_proxy().await },
            );
        }
    ));

    let reloads = Generation::default();
    let reload = {
        let ctx = Rc::clone(ctx);
        let category = category.clone();
        move || {
            let stamp = reloads.advance();
            let recovering = ttl_recovering.replace(false);
            let ctx = Rc::clone(&ctx);
            let category = category.clone();
            let reloads = reloads.clone();
            let (all_row, websites_header, proxy_header) = (
                all_row.clone(),
                websites_header.clone(),
                proxy_header.clone(),
            );
            let (terminate_all, disconnect_all, ttl_queue) = (
                terminate_all.clone(),
                disconnect_all.clone(),
                ttl_queue.clone(),
            );
            let remove_all = remove_all.clone();
            let (ttl_row, ttl, ttl_options, ttl_edits) = (
                ttl_row.clone(),
                ttl.clone(),
                Rc::clone(&ttl_options),
                ttl_edits.clone(),
            );
            let (device_rows, website_rows, proxy_rows) = (
                Rc::clone(&device_rows),
                Rc::clone(&website_rows),
                Rc::clone(&proxy_rows),
            );
            glib::spawn_future_local(async move {
                // Each section is drawn whole, straight after its own read
                // and only by the newest reload: clearing before an await
                // let two overlapping reloads both clear and then both add.
                let edits_before = ttl_edits.current();
                // Behind any idle-limit write still out, so its answer is
                // never from before one.
                let sessions = {
                    let ctx = Rc::clone(&ctx);
                    ttl_queue
                        .answer(async move { ctx.session.active_sessions().await })
                        .await
                };
                let Some(sessions) = sessions else {
                    return;
                };
                let Some(row) = category.upgrade().filter(|_| reloads.is_current(stamp)) else {
                    return;
                };
                device_rows.clear(&row);
                // A choice made after this read was queued has its own write
                // behind it, which decides.
                let chosen_since = !ttl_edits.is_current(edits_before);
                match sessions {
                    Ok(sessions) => {
                        let others = sessions.sessions.iter().filter(|s| !s.is_current).count();
                        all_row.set_subtitle(&t!("settings-devices-other-count", count = others));
                        // Nobody else to log out: the button would confirm a
                        // question about nothing.
                        terminate_all.set_sensitive(others > 0);
                        for session in &sessions.sessions {
                            let entry = device_row(&ctx, &category, &all_row, session);
                            device_rows.add(&row, &entry);
                        }
                        match sessions.inactive_session_ttl_days {
                            _ if chosen_since => {}
                            Some(days) => {
                                let options = options_with(&TTL_OPTIONS, days);
                                let labels: Vec<String> =
                                    options.iter().map(|days| ttl_label(*days)).collect();
                                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                                let selected = options.iter().position(|o| *o == days).unwrap_or(0);
                                *ttl_options.borrow_mut() = options;
                                set_choices(&ctx, &ttl, &labels, selected as u32);
                                ttl_row.set_subtitle(&t!("settings-devices-ttl-subtitle"));
                                ttl.set_sensitive(true);
                            }
                            // The answer came without a usable limit. Never
                            // answered, the chooser stays insensitive rather
                            // than offering its placeholder as the server's;
                            // answered before, what it shows may be old.
                            // Either way the row says so instead of nothing.
                            None => {
                                tracing::warn!("sessions answer carried no idle limit");
                                ttl_row.set_subtitle(&t!("settings-devices-ttl-unknown"));
                            }
                        }
                    }
                    Err(error) => {
                        let failed = read_failed("active sessions", &error);
                        all_row.set_subtitle(&failed);
                        if !chosen_since {
                            ttl_row.set_subtitle(&failed);
                            if recovering {
                                super::read_back_failed(&ctx, &error);
                            }
                        }
                    }
                }

                let sites = ctx.session.web_sessions().await;
                let Some(row) = category.upgrade().filter(|_| reloads.is_current(stamp)) else {
                    return;
                };
                website_rows.clear(&row);
                if let Ok(sites) = &sites {
                    // No website to disconnect: nothing for the question to
                    // be about.
                    disconnect_all.set_sensitive(!sites.is_empty());
                }
                match sites {
                    Ok(sites) if sites.is_empty() => {
                        websites_header.set_subtitle(&t!("settings-devices-no-websites"));
                    }
                    Ok(sites) => {
                        websites_header.set_subtitle(&t!(
                            "settings-devices-website-count",
                            count = sites.len()
                        ));
                        for site in sites {
                            let (entry, disconnect) = super::destructive_button_row(
                                &site.domain,
                                &site.describe(),
                                &t!("settings-devices-disconnect"),
                            );
                            let id = site.id;
                            disconnect.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong]
                                category,
                                #[weak]
                                websites_header,
                                move |_| {
                                    let ctx2 = Rc::clone(&ctx);
                                    run_and_reload(
                                        &ctx,
                                        &category,
                                        Some(websites_header.clone().upcast()),
                                        t!("settings-devices-website-disconnected"),
                                        async move { ctx2.session.disconnect_website(id).await },
                                    );
                                }
                            ));
                            website_rows.add(&row, &entry);
                        }
                    }
                    Err(error) => {
                        websites_header.set_subtitle(&read_failed("connected websites", &error));
                    }
                }

                let proxies = ctx.session.proxies().await;
                let Some(row) = category.upgrade().filter(|_| reloads.is_current(stamp)) else {
                    return;
                };
                proxy_rows.clear(&row);
                // Nothing to remove, nothing for the question to be about.
                remove_all.set_sensitive(proxies.as_ref().is_ok_and(|list| !list.is_empty()));
                match proxies {
                    Ok(proxies) if proxies.is_empty() => {
                        proxy_header.set_subtitle(&t!("settings-devices-no-proxies"));
                    }
                    Ok(proxies) => {
                        let active = proxies.iter().find(|p| p.is_enabled);
                        proxy_header.set_subtitle(&match active {
                            Some(proxy) => t!(
                                "settings-devices-proxy-using",
                                server = proxy.server.as_str(),
                                port = proxy.port.to_string()
                            ),
                            None => t!("settings-devices-proxy-none-in-use", count = proxies.len()),
                        });
                        for proxy in proxies {
                            let (entry, use_button) = button_row(
                                &proxy.server,
                                &proxy.describe(),
                                &if proxy.is_enabled {
                                    t!("settings-devices-proxy-in-use-button")
                                } else {
                                    t!("settings-devices-proxy-use")
                                },
                            );
                            use_button.set_sensitive(!proxy.is_enabled);
                            let remove = gtk::Button::builder()
                                .label(t!("common-remove"))
                                .valign(gtk::Align::Center)
                                .css_classes(["destructive-action"])
                                .build();
                            entry.add_suffix(&remove);
                            let id = proxy.id;
                            let server = proxy.server.clone();
                            use_button.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong]
                                category,
                                #[weak]
                                proxy_header,
                                move |_| {
                                    let ctx2 = Rc::clone(&ctx);
                                    run_and_reload(
                                        &ctx,
                                        &category,
                                        Some(proxy_header.clone().upcast()),
                                        t!("settings-devices-proxy-in-use"),
                                        async move { ctx2.session.enable_proxy(id).await },
                                    );
                                }
                            ));
                            // Its address and sign-in details go with it, and
                            // nothing here brings them back: asked first.
                            remove.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong]
                                category,
                                #[weak]
                                proxy_header,
                                move |_| {
                                    let ctx = Rc::clone(&ctx);
                                    let category = category.clone();
                                    let server = server.clone();
                                    let landing: gtk::Widget = proxy_header.clone().upcast();
                                    glib::spawn_future_local(async move {
                                        if !super::confirm(
                                            &ctx,
                                            &t!(
                                                "settings-devices-remove-proxy-heading",
                                                server = server.as_str()
                                            ),
                                            &t!("settings-devices-remove-proxy-body"),
                                            &t!("common-remove"),
                                        )
                                        .await
                                        {
                                            return;
                                        }
                                        let ctx2 = Rc::clone(&ctx);
                                        run_and_reload(
                                            &ctx,
                                            &category,
                                            Some(landing),
                                            t!("settings-devices-proxy-removed"),
                                            async move { ctx2.session.remove_proxy(id).await },
                                        );
                                    });
                                }
                            ));
                            proxy_rows.add(&row, &entry);
                        }
                    }
                    Err(error) => {
                        proxy_header.set_subtitle(&read_failed("proxies", &error));
                    }
                }
            });
        }
    };

    add_proxy.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        move |_| {
            let category = category.clone();
            dialogs::add_proxy(&ctx, move || super::reload_category(&category))
        }
    ));

    on_open(&row, reload);
    row
}

fn device_row(
    ctx: &Rc<Ctx>,
    category: &WeakCategory,
    landing: &adw::ActionRow,
    session: &ActiveSession,
) -> adw::ActionRow {
    let title = if session.application_name.is_empty() {
        t!("settings-devices-unknown-application")
    } else {
        session.application_name.clone()
    };
    if session.is_current {
        return action_row(&title, &session.describe());
    }
    let (row, button) =
        super::destructive_button_row(&title, &session.describe(), &t!("settings-devices-log-out"));
    let id = session.id;
    let category = category.clone();
    button.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        landing,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run_and_reload(
                &ctx,
                &category,
                Some(landing.clone().upcast()),
                t!("settings-devices-device-logged-out"),
                async move { ctx2.session.terminate_session(id).await },
            );
        }
    ));
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_i18n::with_language;

    #[test]
    fn device_counts_and_idle_choices_read_in_both_languages() {
        let others = |count: usize| t!("settings-devices-other-count", count = count);
        assert_eq!(others(0), "No other device is signed in");
        assert_eq!(others(1), "1 other device");
        assert_eq!(others(3), "3 other devices");
        assert_eq!(ttl_label(90), "After 3 months");
        assert_eq!(ttl_label(183), "After 6 months");
        // A limit set elsewhere is said as the days it is, not as the
        // nearest of Telegram's four.
        assert_eq!(ttl_label(365), "After 365 days");
        assert_eq!(ttl_label(1), "After 1 day");
        with_language("tr", || {
            assert_eq!(others(0), "Başka hiçbir cihazda giriş yapılmamış");
            assert_eq!(others(1), "1 başka cihaz");
            assert_eq!(others(3), "3 başka cihaz");
            assert_eq!(ttl_label(183), "6 ay sonra");
            assert_eq!(ttl_label(365), "365 gün sonra");
            assert_eq!(
                t!(
                    "settings-devices-proxy-using",
                    server = "proxy.example",
                    port = 1080.to_string()
                ),
                "Kullanılan: proxy.example:1080"
            );
        });
    }
}
