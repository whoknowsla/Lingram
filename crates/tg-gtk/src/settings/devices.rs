//! Devices, websites and proxies — everywhere this account reaches from.

use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::ActiveSession;
use tg_i18n::t;

use super::dialogs;
use super::{action_row, button_row, category, on_open, run, run_and_reload, Ctx, DynamicRows};

/// Telegram's own choices for "log out devices that have been idle this
/// long", in days.
const TTL_OPTIONS: [i64; 4] = [7, 30, 90, 183];

/// How one of `TTL_OPTIONS` is offered.
fn ttl_label(days: i64) -> String {
    match days {
        7 => t!("settings-devices-ttl-week"),
        30 => t!("settings-devices-ttl-month"),
        90 => t!("settings-devices-ttl-three-months"),
        _ => t!("settings-devices-ttl-six-months"),
    }
}

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "devices-and-connections",
        &t!("settings-devices-title"),
        &t!("settings-devices-subtitle"),
    )
    .with_icon(&["computer-symbolic", "phone-symbolic"], 1);

    let (all_row, terminate_all) = super::destructive_button_row(
        &t!("settings-devices-other"),
        &t!("common-reading"),
        &t!("settings-devices-log-out-others"),
    );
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

    let ttl_labels: Vec<String> = TTL_OPTIONS.iter().map(|days| ttl_label(*days)).collect();
    let ttl_labels: Vec<&str> = ttl_labels.iter().map(String::as_str).collect();
    let (ttl_row, ttl) = super::choice_row(
        &t!("settings-devices-ttl"),
        &t!("settings-devices-ttl-subtitle"),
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
            let Some(days) = TTL_OPTIONS.get(combo.selected() as usize).copied() else {
                return;
            };
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, t!("settings-devices-ttl-updated"), async move {
                ctx2.session.set_inactive_session_ttl(days).await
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
                t!("settings-devices-websites-disconnected"),
                async move { ctx2.session.disconnect_all_websites().await },
            );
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
    let proxy_rows = Rc::new(DynamicRows::default());
    direct.connect_clicked(clone!(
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
                t!("settings-devices-connecting-directly"),
                async move { ctx2.session.disable_proxy().await },
            );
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
                    all_row.set_subtitle(&t!("settings-devices-other-count", count = others));
                    for session in sessions {
                        let entry = device_row(&ctx, &row, &all_row, &session);
                        device_rows.add(&row, &entry);
                    }
                }

                website_rows.clear(&row);
                match ctx.session.web_sessions().await {
                    Ok(sites) if !sites.is_empty() => {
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
                                        t!("settings-devices-website-disconnected"),
                                        async move { ctx2.session.disconnect_website(id).await },
                                    );
                                }
                            ));
                            website_rows.add(&row, &entry);
                        }
                    }
                    _ => websites_header.set_subtitle(&t!("settings-devices-no-websites")),
                }

                proxy_rows.clear(&row);
                match ctx.session.proxies().await {
                    Ok(proxies) if !proxies.is_empty() => {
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
                                        t!("settings-devices-proxy-in-use"),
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
                                        t!("settings-devices-proxy-removed"),
                                        async move { ctx2.session.remove_proxy(id).await },
                                    );
                                }
                            ));
                            proxy_rows.add(&row, &entry);
                        }
                    }
                    _ => proxy_header.set_subtitle(&t!("settings-devices-no-proxies")),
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
        with_language("tr", || {
            assert_eq!(others(0), "Başka hiçbir cihazda giriş yapılmamış");
            assert_eq!(others(1), "1 başka cihaz");
            assert_eq!(others(3), "3 başka cihaz");
            assert_eq!(ttl_label(183), "6 ay sonra");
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
