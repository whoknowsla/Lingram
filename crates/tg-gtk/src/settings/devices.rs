//! Devices, websites and proxies — everywhere this account reaches from.

use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::ActiveSession;

use super::dialogs;
use super::{action_row, button_row, category, on_open, run, run_and_reload, Ctx, DynamicRows};

/// Telegram's own choices for "log out devices that have been idle this long".
const TTL_OPTIONS: [(&str, i64); 4] = [
    ("After 1 week", 7),
    ("After 1 month", 30),
    ("After 3 months", 90),
    ("After 6 months", 183),
];

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "devices-and-connections",
        "Devices and connections",
        "Logged-in devices, connected websites, proxies",
    )
    .with_icon(&["computer-symbolic", "phone-symbolic"], 1);

    let (all_row, terminate_all) =
        super::destructive_button_row("Other devices", "Reading…", "Log out everywhere else");
    row.add_row(&all_row);
    terminate_all.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong(rename_to = category)]
        row,
        move |_| {
            let ctx = Rc::clone(&ctx);
            let category = category.clone();
            glib::spawn_future_local(async move {
                if super::confirm(
                    &ctx,
                    "Log out everywhere else?",
                    "Every other device signed in with this account will be logged out.",
                    "Log out",
                )
                .await
                {
                    let ctx2 = Rc::clone(&ctx);
                    run_and_reload(
                        &ctx,
                        &category,
                        None,
                        "Other devices logged out",
                        async move { ctx2.session.terminate_other_sessions().await },
                    );
                }
            });
        }
    ));

    let ttl_labels: Vec<&str> = TTL_OPTIONS.iter().map(|(label, _)| *label).collect();
    let (ttl_row, ttl) = super::choice_row(
        "Log out idle devices",
        "Devices you have not used for this long are signed out",
        &ttl_labels,
        1,
    );
    row.add_row(ttl_row.widget());
    ttl.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some((_, days)) = TTL_OPTIONS.get(combo.selected() as usize).copied() else {
                return;
            };
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Updated", async move {
                ctx2.session.set_inactive_session_ttl(days).await
            });
        }
    ));

    let device_rows = Rc::new(DynamicRows::default());

    // -- Websites ----------------------------------------------------------
    let (websites_header, disconnect_all) =
        super::destructive_button_row("Connected websites", "Reading…", "Disconnect all");
    row.add_row(&websites_header);
    let website_rows = Rc::new(DynamicRows::default());
    disconnect_all.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong(rename_to = category)]
        row,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run_and_reload(
                &ctx,
                &category,
                None,
                "All websites disconnected",
                async move { ctx2.session.disconnect_all_websites().await },
            );
        }
    ));

    // -- Proxies -----------------------------------------------------------
    let (proxy_header, add_proxy) = button_row("Proxies", "Reading…", "Add a proxy…");
    row.add_row(&proxy_header);
    let (direct_row, direct) =
        button_row("Connect directly", "Stop using any proxy", "Use no proxy");
    row.add_row(&direct_row);
    let proxy_rows = Rc::new(DynamicRows::default());
    direct.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong(rename_to = category)]
        row,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run_and_reload(&ctx, &category, None, "Connecting directly", async move {
                ctx2.session.disable_proxy().await
            });
        }
    ));

    let reload = {
        let ctx = Rc::clone(ctx);
        let row = row.clone();
        let all_row = all_row.clone();
        let websites_header = websites_header.clone();
        let proxy_header = proxy_header.clone();
        let device_rows = Rc::clone(&device_rows);
        let website_rows = Rc::clone(&website_rows);
        let proxy_rows = Rc::clone(&proxy_rows);
        move || {
            let ctx = Rc::clone(&ctx);
            let row = row.clone();
            let all_row = all_row.clone();
            let websites_header = websites_header.clone();
            let proxy_header = proxy_header.clone();
            let device_rows = Rc::clone(&device_rows);
            let website_rows = Rc::clone(&website_rows);
            let proxy_rows = Rc::clone(&proxy_rows);
            glib::spawn_future_local(async move {
                device_rows.clear(&row);
                if let Ok(sessions) = ctx.session.active_sessions().await {
                    let others = sessions.iter().filter(|s| !s.is_current).count();
                    all_row.set_subtitle(&match others {
                        0 => "No other device is signed in".to_owned(),
                        1 => "1 other device".to_owned(),
                        n => format!("{n} other devices"),
                    });
                    for session in sessions {
                        let entry = device_row(&ctx, &row, &all_row, &session);
                        device_rows.add(&row, &entry);
                    }
                }

                website_rows.clear(&row);
                match ctx.session.web_sessions().await {
                    Ok(sites) if !sites.is_empty() => {
                        websites_header.set_subtitle(&match sites.len() {
                            1 => "1 website".to_owned(),
                            n => format!("{n} websites"),
                        });
                        for site in sites {
                            let (entry, disconnect) = super::destructive_button_row(
                                &site.domain,
                                &site.describe(),
                                "Disconnect",
                            );
                            let id = site.id;
                            disconnect.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong(rename_to = category)]
                                row,
                                #[strong]
                                websites_header,
                                move |_| {
                                    let ctx2 = Rc::clone(&ctx);
                                    run_and_reload(
                                        &ctx,
                                        &category,
                                        Some(websites_header.clone().upcast()),
                                        "Website disconnected",
                                        async move { ctx2.session.disconnect_website(id).await },
                                    );
                                }
                            ));
                            website_rows.add(&row, &entry);
                        }
                    }
                    _ => websites_header.set_subtitle("No websites are connected"),
                }

                proxy_rows.clear(&row);
                match ctx.session.proxies().await {
                    Ok(proxies) if !proxies.is_empty() => {
                        let active = proxies.iter().find(|p| p.is_enabled);
                        proxy_header.set_subtitle(&match active {
                            Some(proxy) => format!("Using {}:{}", proxy.server, proxy.port),
                            None => format!("{} configured, none in use", proxies.len()),
                        });
                        for proxy in proxies {
                            let (entry, use_button) = button_row(
                                &proxy.server,
                                &proxy.describe(),
                                if proxy.is_enabled { "In use" } else { "Use" },
                            );
                            use_button.set_sensitive(!proxy.is_enabled);
                            let remove = gtk::Button::builder()
                                .label("Remove")
                                .valign(gtk::Align::Center)
                                .css_classes(["destructive-action"])
                                .build();
                            entry.add_suffix(&remove);
                            let id = proxy.id;
                            use_button.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong(rename_to = category)]
                                row,
                                #[strong]
                                proxy_header,
                                move |_| {
                                    let ctx2 = Rc::clone(&ctx);
                                    run_and_reload(
                                        &ctx,
                                        &category,
                                        Some(proxy_header.clone().upcast()),
                                        "Proxy in use",
                                        async move { ctx2.session.enable_proxy(id).await },
                                    );
                                }
                            ));
                            remove.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong(rename_to = category)]
                                row,
                                #[strong]
                                proxy_header,
                                move |_| {
                                    let ctx2 = Rc::clone(&ctx);
                                    run_and_reload(
                                        &ctx,
                                        &category,
                                        Some(proxy_header.clone().upcast()),
                                        "Proxy removed",
                                        async move { ctx2.session.remove_proxy(id).await },
                                    );
                                }
                            ));
                            proxy_rows.add(&row, &entry);
                        }
                    }
                    _ => proxy_header.set_subtitle("No proxies configured"),
                }
            });
        }
    };

    add_proxy.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong(rename_to = category)]
        row,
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
    category: &super::Category,
    landing: &adw::ActionRow,
    session: &ActiveSession,
) -> adw::ActionRow {
    let title = if session.application_name.is_empty() {
        "Unknown application".to_owned()
    } else {
        session.application_name.clone()
    };
    if session.is_current {
        return action_row(&title, &session.describe());
    }
    let (row, button) = super::destructive_button_row(&title, &session.describe(), "Log out");
    let id = session.id;
    let category = category.clone();
    let landing: gtk::Widget = landing.clone().upcast();
    button.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run_and_reload(
                &ctx,
                &category,
                Some(landing.clone()),
                "Device logged out",
                async move { ctx2.session.terminate_session(id).await },
            );
        }
    ));
    row
}
