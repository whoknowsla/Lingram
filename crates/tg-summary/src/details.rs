//! A message's details: its identifiers and exact times, as label and value
//! pairs the details window reads one per row.

use tg_core::types::Message;
use tg_i18n::t;

/// `(label, value)` for every detail the message has, in reading order.
/// `sender` is the sender's name when it is known, and `forward_source` the
/// name of the person or chat a forwarded message came from
/// (`Store::forward_source_name`).
pub fn message_details(
    message: &Message,
    sender: Option<&str>,
    forward_source: Option<&str>,
) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    lines.push((
        t!("details-message-id"),
        server_message_id(message.id).to_string(),
    ));
    lines.push((t!("details-chat-id"), message.chat_id.to_string()));
    if message.date > 0 {
        lines.push((t!("details-sent"), exact_time(message.date)));
    }
    if message.edit_date > 0 {
        lines.push((t!("details-edited"), exact_time(message.edit_date)));
    }
    if let Some(sender) = sender.filter(|name| !name.trim().is_empty()) {
        lines.push((t!("details-sender"), tg_core::text::sanitize_spoken(sender)));
    }
    if let Some(user_id) = message.sender_user_id {
        lines.push((t!("details-sender-id"), user_id.to_string()));
    } else if let Some(chat_id) = message.sender_chat_id {
        lines.push((t!("details-sender-id"), chat_id.to_string()));
    }
    if let Some(origin) = &message.forward_origin {
        let source = tg_core::text::sanitize_spoken(forward_source.unwrap_or(""));
        if !source.trim().is_empty() {
            lines.push((t!("details-forwarded-from"), source));
        }
        // Who signed the post, on a line of its own: never the source.
        let author = crate::forward_author(origin);
        if !author.is_empty() {
            lines.push((t!("details-forward-author"), author));
        }
    }
    if let Some(info) = &message.reply_info {
        lines.push((t!("details-replies"), info.reply_count.to_string()));
    }
    lines
}

/// What is wrong with typed coordinates, said in the location dialog.
pub fn coordinate_problem(problem: tg_core::location::CoordinateProblem) -> String {
    use tg_core::location::CoordinateProblem as P;
    match problem {
        P::LatitudeMissing => t!("attach-location-latitude-missing"),
        P::LatitudeInvalid => t!("attach-location-latitude-invalid"),
        P::LatitudeOutOfRange => t!("attach-location-latitude-range"),
        P::LongitudeMissing => t!("attach-location-longitude-missing"),
        P::LongitudeInvalid => t!("attach-location-longitude-invalid"),
        P::LongitudeOutOfRange => t!("attach-location-longitude-range"),
    }
}

/// The identifier Telegram itself numbers the message by, the one in its
/// `t.me` link: TDLib keeps it shifted past twenty type bits. A message not
/// yet on the server keeps TDLib's own number.
pub fn server_message_id(id: i64) -> i64 {
    if id > 0 && id & ((1 << 20) - 1) == 0 {
        id >> 20
    } else {
        id
    }
}

/// Date and time to the second, in the local time zone: `YYYY-MM-DD`, the
/// same in every language, then the time on the clock in force.
pub fn exact_time(unix: i64) -> String {
    match tg_core::localtime::local_time(unix) {
        Some(local) => {
            let seconds = (unix + local.utc_offset_secs).rem_euclid(60);
            format!(
                "{:04}-{:02}-{:02} {}",
                local.year,
                local.month,
                local.day,
                crate::clock::clock(
                    crate::clock::hour_cycle(),
                    local.hour,
                    local.minute,
                    Some(seconds)
                )
            )
        }
        None => unix.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_id_is_unshifted_and_a_local_one_kept() {
        assert_eq!(server_message_id(42 << 20), 42);
        assert_eq!(server_message_id((42 << 20) + 1), (42 << 20) + 1);
    }

    #[test]
    fn exact_times_carry_seconds() {
        let text = exact_time(1_700_000_007);
        assert_eq!(text.len(), 19, "{text}");
        assert_eq!(&text[4..5], "-");
        assert_eq!(&text[10..11], " ");
        assert_eq!(&text[13..14], ":");
        assert_eq!(&text[16..17], ":");
        // Every zone's offset in 2023 is whole minutes, so the seconds are
        // the instant's own: 1_699_999_980 is a whole minute.
        assert!(text.ends_with(":27"), "{text}");
        assert!(exact_time(1_700_000_028).ends_with(":48"));
    }
}
