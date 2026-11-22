//! Following a link from a window that is not a conversation: the chat
//! information window's bio rows.
//!
//! A conversation follows the links in its messages itself
//! (`chat_view::open_url` and the functions beside it). This is the same
//! policy for a window with no conversation of its own: anything that leaves
//! Lingram passes `tg_core::launch::uri_policy` first, a Telegram link is
//! resolved by TDLib rather than by its shape, and every chat a link reaches
//! is opened through the caller's own open-chat path, only once the store
//! holds it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::links::{self, ChatInvite, ChatJoin, InviteChatKind, LinkAction, TelegramLink};
use tg_core::types::{ChatId, ChatKind, ChatMemberStatus, UserKind};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};

/// What following a link needs from the window it starts in.
pub(crate) struct LinkContext {
    pub session: Arc<Session>,
    pub announcer: Announcer,
    /// The window a question is asked over. Weak: the window owns the rows
    /// that hold this.
    pub window: glib::WeakRef<gtk::Window>,
    /// Set while one of the window's own questions is up, so its Escape
    /// answers the question rather than closing the window behind it.
    pub dialog_open: Rc<Cell<bool>>,
    /// Opens a chat the store already holds.
    pub open_chat: Rc<dyn Fn(ChatId)>,
}

/// Does what activating `action` in a message does.
pub(crate) fn follow(ctx: &Rc<LinkContext>, action: LinkAction) {
    match action {
        LinkAction::Open(url) => open_url(ctx, &url),
        LinkAction::Email(address) => open_external(ctx, &format!("mailto:{address}")),
        LinkAction::Phone(number) => open_external(ctx, &format!("tel:{number}")),
        LinkAction::Mention(username) => open_username(ctx, username),
        LinkAction::MentionUser(user_id) => open_person(ctx, user_id),
        // A command is sent to the chat it was written in; outside one there
        // is nowhere to send it, and `links::profile_links` never lists one.
        LinkAction::Command(_) => {}
    }
}

/// A Telegram link stays inside Lingram; anything else is the desktop's.
fn open_url(ctx: &Rc<LinkContext>, url: &str) {
    let Some(url) = links::normalized_telegram_link(url) else {
        open_external(ctx, url);
        return;
    };
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        match ctx.session.telegram_link(&url).await {
            Ok(link) => follow_telegram_link(&ctx, link),
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("chat-view-link-failed", error = error.to_string()),
            ),
        }
    });
}

/// Goes where a link TDLib has already read leads. A link Telegram hands
/// over as an object, such as a Premium payment link, comes here directly:
/// turning it back into an address loses what only the object says (an
/// autostart bot link has no address at all).
fn follow_telegram_link(ctx: &Rc<LinkContext>, link: TelegramLink) {
    match link {
        TelegramLink::PublicChat {
            username,
            draft_text,
            ..
        } => {
            if !draft_text.is_empty() {
                ctx.announcer
                    .announce(Class::Info, &t!("chat-view-link-draft-unsupported"));
            }
            open_username(ctx, username);
        }
        TelegramLink::ChatInvite { invite_link } => open_invite(ctx, invite_link),
        TelegramLink::Message { url } => open_message_chat(ctx, url),
        TelegramLink::User { user_id } => open_person(ctx, user_id),
        // A link TDLib says starts its bot by itself (the Premium bot's)
        // opens the bot's chat and sends the start there, where the bot's
        // answer is read.
        TelegramLink::BotStart {
            bot_username,
            start_parameter,
            autostart: true,
        } if !start_parameter.is_empty() => autostart_bot(ctx, bot_username, start_parameter),
        // Any other bot link opens the bot's chat; its start parameter is
        // sent only from a conversation, where the bot's START is offered,
        // and that is said rather than left to be assumed.
        TelegramLink::BotStart {
            bot_username,
            start_parameter,
            ..
        } => {
            if !start_parameter.is_empty() {
                ctx.announcer
                    .announce(Class::Info, &t!("link-open-bot-start-not-sent"));
            }
            open_username(ctx, bot_username);
        }
        TelegramLink::Invoice { name } => {
            let Some(window) = ctx.window.upgrade() else {
                return;
            };
            let dialog_open = Rc::clone(&ctx.dialog_open);
            crate::payment::start_invoice(
                &window,
                &ctx.session,
                &ctx.announcer,
                tg_core::payment::InputInvoice::Name(name),
                Rc::new(move |open| dialog_open.set(open)),
                Rc::new(|| {}),
                None,
            );
        }
        TelegramLink::PremiumFeatures => {
            if let Some(window) = ctx.window.upgrade() {
                let follow = Rc::downgrade(ctx);
                crate::premium::present(
                    &window,
                    &ctx.session,
                    &ctx.announcer,
                    Rc::new(move |link| {
                        if let Some(ctx) = follow.upgrade() {
                            follow_telegram_link(&ctx, link);
                        }
                    }),
                );
            }
        }
        TelegramLink::InstantView { url, fallback_url } => {
            if let Some(window) = ctx.window.upgrade() {
                let follow = Rc::downgrade(ctx);
                crate::instant_view::open(
                    &window,
                    &ctx.session,
                    &ctx.announcer,
                    url,
                    fallback_url,
                    Rc::new(move |url| {
                        if let Some(ctx) = follow.upgrade() {
                            open_url(&ctx, &url);
                        }
                    }),
                );
            }
        }
        // A mini app belongs to a conversation: it is opened in the
        // chat it was sent to, which a profile window is not.
        TelegramLink::WebApp { .. } | TelegramLink::MainWebApp { .. } => ctx
            .announcer
            .announce(Class::Info, &t!("link-open-mini-app-from-chat")),
        TelegramLink::Unsupported { .. } => ctx
            .announcer
            .announce(Class::Urgent, &t!("chat-view-link-unsupported")),
    }
}

/// Opens a bot's chat and sends it `parameter` as this account's start,
/// which TDLib says an autostart link sends without asking.
fn autostart_bot(ctx: &Rc<LinkContext>, username: String, parameter: String) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        let chat = match ctx.session.search_public_chat(&username).await {
            Ok(chat) => chat,
            Err(error) => {
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-username-failed", error = error.to_string()),
                );
                return;
            }
        };
        let bot = match chat.kind {
            ChatKind::Private { user_id }
                if ctx
                    .session
                    .store
                    .user(user_id)
                    .is_some_and(|user| user.kind == UserKind::Bot) =>
            {
                user_id
            }
            _ => {
                ctx.announcer
                    .announce(Class::Urgent, &t!("chat-view-link-not-a-bot"));
                return;
            }
        };
        (ctx.open_chat)(chat.id);
        match ctx.session.send_bot_start(bot, chat.id, &parameter).await {
            Ok(()) => ctx
                .announcer
                .announce(Class::Info, &t!("chat-view-bot-started")),
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("chat-view-could-not-send", error = error.to_string()),
            ),
        }
    });
}

/// A public chat by its username. A group or channel this account is not
/// in is offered to join first, as a conversation offers it, because its
/// conversation alone would only say that joining is needed; one this
/// account was banned from is not opened.
fn open_username(ctx: &Rc<LinkContext>, username: String) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        let chat = match ctx.session.search_public_chat(&username).await {
            Ok(chat) => chat,
            Err(error) => {
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-username-failed", error = error.to_string()),
                );
                return;
            }
        };
        let is_group = matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { .. }
        );
        match ctx.session.store.member_status(&chat) {
            Some(ChatMemberStatus::Left) if is_group => offer_join(&ctx, chat).await,
            Some(ChatMemberStatus::Banned { .. }) if is_group => ctx
                .announcer
                .announce(Class::Urgent, &t!("chat-view-cannot-join")),
            _ => (ctx.open_chat)(chat.id),
        }
    });
}

/// Asks before joining a public group or channel found by its username,
/// with what its profile says about it, and joins only on Join.
async fn offer_join(ctx: &Rc<LinkContext>, chat: tg_core::types::Chat) {
    let Some(window) = ctx.window.upgrade() else {
        return;
    };
    let profile = ctx
        .session
        .chat_profile(chat.id)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "loading public chat preview failed");
            tg_core::types::ChatProfile::bare(chat.id, chat.kind, chat.title.clone())
        });
    let title = if profile.title.trim().is_empty() {
        t!("chat-view-unnamed-chat")
    } else {
        profile.title.trim().to_owned()
    };
    let dialog = adw::AlertDialog::new(
        Some(&t!("chat-view-join-question", title = title.as_str())),
        Some(&tg_summary::public_chat_join_preview(&profile)),
    );
    dialog.add_responses(&[
        ("cancel", t!("common-cancel").as_str()),
        ("join", t!("chat-view-join").as_str()),
    ]);
    dialog.set_default_response(Some("join"));
    dialog.set_close_response("cancel");
    dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
    ctx.dialog_open.set(true);
    let response = dialog.choose_future(Some(&window)).await;
    ctx.dialog_open.set(false);
    if response != "join" {
        return;
    }
    let kind = if chat.kind.is_channel() {
        InviteChatKind::Channel
    } else {
        InviteChatKind::Group
    };
    match ctx.session.join_chat(chat.id).await {
        Ok(result) => finish_join(ctx, result, kind),
        Err(error) => ctx.announcer.announce(
            Class::Urgent,
            &t!("chat-view-join-failed", error = error.to_string()),
        ),
    }
}

fn open_person(ctx: &Rc<LinkContext>, user_id: i64) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        match ctx.session.private_chat_id(user_id).await {
            Ok(chat_id) => (ctx.open_chat)(chat_id),
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("chat-view-person-failed", error = error.to_string()),
            ),
        }
    });
}

/// A link to a message opens the chat it is in. This window has no history
/// to jump inside, so the message itself is not reached, and that is said.
fn open_message_chat(ctx: &Rc<LinkContext>, url: String) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        let chat_id = match ctx.session.resolve_message_link(&url).await {
            Ok(target) => ctx.session.openable_chat(target.chat_id).await,
            Err(error) => Err(error),
        };
        match chat_id {
            Ok(chat_id) => {
                (ctx.open_chat)(chat_id);
                ctx.announcer
                    .announce(Class::Info, &t!("profile-link-message-chat"));
            }
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("chat-view-message-link-failed", error = error.to_string()),
            ),
        }
    });
}

fn open_invite(ctx: &Rc<LinkContext>, invite_link: String) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        let invite = match ctx.session.check_chat_invite(&invite_link).await {
            Ok(invite) => invite,
            Err(error) => {
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-invite-failed", error = error.to_string()),
                );
                return;
            }
        };
        if invite.chat_id != 0 {
            match ctx.session.openable_chat(invite.chat_id).await {
                Ok(chat_id) => (ctx.open_chat)(chat_id),
                Err(error) => ctx.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-invite-failed", error = error.to_string()),
                ),
            }
            return;
        }
        if !confirm_join(&ctx, &invite).await {
            return;
        }
        match ctx.session.join_chat_by_invite(&invite_link).await {
            Ok(result) => finish_join(&ctx, result, invite.kind),
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("chat-view-join-failed", error = error.to_string()),
            ),
        }
    });
}

/// The question a conversation asks before joining through an invite: the
/// chat's title, what it is and how many are in it, and Join (or Request to
/// join) only where the link can be used without paying.
async fn confirm_join(ctx: &Rc<LinkContext>, invite: &ChatInvite) -> bool {
    let Some(window) = ctx.window.upgrade() else {
        return false;
    };
    let title = if invite.title.trim().is_empty() {
        t!("chat-view-unnamed-chat")
    } else {
        invite.title.trim().to_owned()
    };
    let dialog = adw::AlertDialog::new(
        Some(&t!("chat-view-join-question", title = title.as_str())),
        Some(&tg_summary::chat_invite_preview(invite)),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.set_close_response("cancel");
    if !invite.requires_subscription {
        let label = if invite.creates_join_request {
            t!("chat-view-request-to-join")
        } else {
            t!("chat-view-join")
        };
        dialog.add_response("join", &label);
        dialog.set_default_response(Some("join"));
        dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
    }
    ctx.dialog_open.set(true);
    let response = dialog.choose_future(Some(&window)).await;
    ctx.dialog_open.set(false);
    response == "join"
}

fn finish_join(ctx: &Rc<LinkContext>, result: ChatJoin, kind: InviteChatKind) {
    let channel = kind == InviteChatKind::Channel;
    let (class, message) = match result {
        ChatJoin::Joined(chat_id) => {
            let ctx = Rc::clone(ctx);
            glib::spawn_future_local(async move {
                match ctx.session.openable_chat(chat_id).await {
                    Ok(chat_id) => (ctx.open_chat)(chat_id),
                    Err(error) => ctx.announcer.announce(
                        Class::Urgent,
                        &t!("chat-view-invite-failed", error = error.to_string()),
                    ),
                }
            });
            return;
        }
        ChatJoin::RequestSent if channel => {
            (Class::Info, t!("chat-view-join-request-sent-channel"))
        }
        ChatJoin::RequestSent => (Class::Info, t!("chat-view-join-request-sent-group")),
        ChatJoin::ApprovalRequired => (Class::Urgent, t!("chat-view-join-needs-bot")),
        ChatJoin::Declined if channel => (Class::Urgent, t!("chat-view-join-declined-channel")),
        ChatJoin::Declined => (Class::Urgent, t!("chat-view-join-declined-group")),
        ChatJoin::Unsupported(_) if channel => {
            (Class::Urgent, t!("chat-view-join-unsupported-channel"))
        }
        ChatJoin::Unsupported(_) => (Class::Urgent, t!("chat-view-join-unsupported-group")),
    };
    ctx.announcer.announce(class, &message);
}

/// Hands a URI to the desktop once `launch::uri_policy` allows it, asking
/// first, with the whole URI, where the policy says to. Announced either
/// way: a link that silently does nothing cannot be told from a key that did
/// not register.
pub(crate) fn open_external(ctx: &Rc<LinkContext>, uri: &str) {
    match tg_core::launch::uri_policy(uri) {
        tg_core::launch::UriPolicy::Open(uri) => launch(ctx, uri),
        tg_core::launch::UriPolicy::Confirm(uri) => {
            let ctx = Rc::clone(ctx);
            glib::spawn_future_local(async move {
                let Some(window) = ctx.window.upgrade() else {
                    return;
                };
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
                ctx.dialog_open.set(true);
                let response = dialog.choose_future(Some(&window)).await;
                ctx.dialog_open.set(false);
                if response == "open" {
                    launch(&ctx, uri);
                } else {
                    ctx.announcer
                        .announce(Class::Info, &t!("chat-view-link-not-opened"));
                }
            });
        }
    }
}

fn launch(ctx: &Rc<LinkContext>, uri: String) {
    let launcher = gtk::UriLauncher::new(&uri);
    let ctx = Rc::clone(ctx);
    let window = ctx.window.upgrade();
    launcher.launch(
        window.as_ref(),
        gtk::gio::Cancellable::NONE,
        move |result| match result {
            Ok(()) => ctx.announcer.announce(
                Class::Info,
                &t!("chat-view-link-opened", host = links::link_host(&uri)),
            ),
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("chat-view-link-open-failed", error = error.to_string()),
            ),
        },
    );
}
