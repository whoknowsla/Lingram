//! Bot commands and the `/`-completion the composer offers for them.
//!
//! Pure, because this is the part that has to be right: the popup opens and
//! closes on every keystroke, and a rule hidden in a `connect_changed`
//! callback could not be tested at all. `tg-gtk` supplies the text and the
//! caret, this decides whether a completion is being typed, which commands
//! match, and what the text becomes when one is accepted.
//!
//! Telegram's own rule, which Unigram follows: a command completes where a
//! command would be *valid* — at the very start of the message, or straight
//! after a space — and stops at the first character a command cannot contain.
//! Typing `/` in the middle of a word (a URL path, a date) is not a command
//! and must not steal the keyboard.

use std::ops::Range;

/// One command a bot in this chat advertises. `bot_username` is empty in a
/// private chat with a single bot, and set in a group, where several bots can
/// offer the same name and `/kick@moderator` is how you say which.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BotCommand {
    /// Without the leading slash, as TDLib gives it.
    pub command: String,
    pub description: String,
    pub bot_username: String,
}

impl BotCommand {
    /// What typing this command out looks like, including the slash and the
    /// `@bot` qualifier where one is needed.
    pub fn typed(&self) -> String {
        if self.bot_username.is_empty() {
            format!("/{}", self.command)
        } else {
            format!("/{}@{}", self.command, self.bot_username)
        }
    }
}

/// A completion in progress: the `/` and everything command-like typed after
/// it, up to the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandQuery {
    /// Character index of the `/` in the composer text.
    pub start: usize,
    /// What was typed after the slash, possibly empty (the popup opens on the
    /// bare `/`, which is what makes it a menu of what the bot can do).
    pub prefix: String,
}

/// True for the characters a Telegram bot command may contain.
fn is_command_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether the composer is currently typing a command, given the caret at
/// `caret` characters into `text`.
///
/// `None` closes the popup — which is also what happens as soon as a space is
/// typed, because the word is finished and anything after it is an argument.
pub fn active_query(text: &str, caret: usize) -> Option<CommandQuery> {
    let (start, prefix) = crate::completion::trigger_query(text, caret, '/', is_command_char)?;
    Some(CommandQuery { start, prefix })
}

/// The commands that still match what has been typed, in the order the bot
/// declared them. Matching is case-insensitive because the popup is a reading
/// aid, not a spelling test.
///
/// In a group several bots may offer the same command; each row reads as
/// `/kick@moderator`, so they are told apart by ear. Typing the `@` ends the
/// word, as it does in Unigram, and closes the popup.
pub fn matching<'a>(commands: &'a [BotCommand], query: &CommandQuery) -> Vec<&'a BotCommand> {
    commands
        .iter()
        .filter(|candidate| {
            crate::completion::starts_with_ignore_ascii_case(&candidate.command, &query.prefix)
        })
        .collect()
}

/// An accepted command, both as the whole new composer text and as the one
/// edit that turns the old text into it — the widget applies the edit, so
/// formatting elsewhere in the text survives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandCompletion {
    pub text: String,
    /// Character offset of the caret in `text`.
    pub caret: usize,
    /// Character range of the old text that `inserted` replaces.
    pub replaced: Range<usize>,
    pub inserted: String,
}

/// Applies a completion, or `None` when `query` no longer describes `text`.
///
/// A trailing space is part of the completion: most commands take arguments,
/// and a user who has just pressed Tab should be able to type one without
/// first pressing space — while Enter still sends immediately, trailing space
/// and all, because TDLib trims it. A caret inside the command word finishes
/// the whole word (see [`crate::completion::splice`]).
///
/// An `@bot` qualifier already attached to that word (`/ki|ck@bot`) is part
/// of the command being replaced, not text after it: the accepted command
/// brings its own qualifier, or none, and leaving the old one behind would
/// read `/kick@moderator @bot`.
pub fn complete(
    text: &str,
    query: &CommandQuery,
    command: &BotCommand,
) -> Option<CommandCompletion> {
    let mut splice = crate::completion::splice(
        text,
        query.start,
        &query.prefix,
        '/',
        is_command_char,
        &command.command,
    )?;
    absorb_qualifier(text, &mut splice);
    let inserted = format!("{} ", command.typed());
    let caret = splice.replaced.start + inserted.chars().count();
    Some(CommandCompletion {
        text: format!("{}{inserted}{}", splice.head, splice.tail),
        caret,
        replaced: splice.replaced,
        inserted,
    })
}

/// Widens `splice` over an `@username` qualifier that directly follows the
/// command word it replaces, and the one space after it.
///
/// Only when the replaced range ends on a command character, so the `@` is
/// glued to the word: after a space it begins a mention of its own, and
/// after a bare `/` there is no command word for it to qualify.
fn absorb_qualifier(text: &str, splice: &mut crate::completion::Splice) {
    let chars: Vec<char> = text.chars().collect();
    let end = splice.replaced.end;
    let glued = end > splice.replaced.start + 1
        && chars.get(end - 1).copied().is_some_and(is_command_char)
        && chars.get(end) == Some(&'@');
    if !glued {
        return;
    }
    let mut qualified = end + 1;
    while chars.get(qualified).copied().is_some_and(is_command_char) {
        qualified += 1;
    }
    if chars.get(qualified) == Some(&' ') {
        qualified += 1;
    }
    splice.replaced.end = qualified;
    splice.tail = chars[qualified..].iter().collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, description: &str) -> BotCommand {
        BotCommand {
            command: name.into(),
            description: description.into(),
            bot_username: String::new(),
        }
    }

    fn commands() -> Vec<BotCommand> {
        vec![
            command("start", "Start the bot"),
            command("kick", "Remove a member"),
            command("kickall", "Remove everyone"),
            command("help", "Show help"),
        ]
    }

    #[test]
    fn a_bare_slash_opens_the_whole_menu() {
        let query = active_query("/", 1).expect("query");
        assert_eq!(query.start, 0);
        assert_eq!(query.prefix, "");
        assert_eq!(matching(&commands(), &query).len(), 4);
    }

    /// The reported flow: type `/ki`, see `/kick`.
    #[test]
    fn a_partial_command_narrows_the_list() {
        let query = active_query("/ki", 3).expect("query");
        assert_eq!(query.prefix, "ki");
        let all = commands();
        let matched: Vec<&str> = matching(&all, &query)
            .iter()
            .map(|c| c.command.as_str())
            .collect();
        assert_eq!(matched, vec!["kick", "kickall"]);
    }

    #[test]
    fn matching_ignores_case() {
        let query = active_query("/KI", 3).expect("query");
        assert_eq!(matching(&commands(), &query).len(), 2);
    }

    /// A slash inside a word is not a command: a URL or a date must not open
    /// the popup and take the keyboard.
    #[test]
    fn a_slash_mid_word_is_not_a_command() {
        assert_eq!(active_query("http://example.com/pa", 21), None);
        assert_eq!(active_query("12/34", 5), None);
    }

    #[test]
    fn a_slash_after_a_space_is_a_command() {
        let query = active_query("look /he", 8).expect("query");
        assert_eq!(query.start, 5);
        assert_eq!(query.prefix, "he");
    }

    /// Once a space is typed the word is finished; what follows is an
    /// argument, and the popup must be out of the way.
    #[test]
    fn a_finished_word_closes_the_popup() {
        assert_eq!(active_query("/kick ", 6), None);
        assert_eq!(active_query("/kick someone", 13), None);
        assert_eq!(active_query("hello", 5), None);
        assert_eq!(active_query("", 0), None);
    }

    /// The caret is what decides, not the end of the text: editing back into
    /// a command reopens the completion for it.
    #[test]
    fn the_caret_decides_which_word_is_being_completed() {
        let query = active_query("/kick someone", 3).expect("query");
        assert_eq!(query.prefix, "ki");
        assert_eq!(active_query("/kick someone", 9), None);
    }

    /// What accepting `name` does to `text` with the caret at `caret`.
    fn accept(text: &str, caret: usize, name: &str) -> (String, usize) {
        let query = active_query(text, caret).expect("query");
        let completed = complete(text, &query, &command(name, "")).expect("completion");
        // The edit the widget applies produces the same text.
        let mut edited: Vec<char> = text.chars().collect();
        edited.splice(completed.replaced.clone(), completed.inserted.chars());
        assert_eq!(edited.into_iter().collect::<String>(), completed.text);
        (completed.text, completed.caret)
    }

    #[test]
    fn completing_replaces_only_the_command_and_leaves_the_caret_after_it() {
        assert_eq!(accept("/ki", 3, "kick"), ("/kick ".into(), 6));
    }

    #[test]
    fn completing_keeps_the_rest_of_the_line() {
        // The space that was already there is not doubled.
        assert_eq!(
            accept("/ki someone", 3, "kick"),
            ("/kick someone".into(), 6)
        );
        assert_eq!(accept("look /he", 8, "help"), ("look /help ".into(), 11));
    }

    /// Arrowing back into a command and accepting finishes that word; the
    /// part after the caret is not left behind as `/kick ck someone`.
    #[test]
    fn completing_with_the_caret_inside_the_word_replaces_the_whole_word() {
        assert_eq!(
            accept("/kick someone", 3, "kick"),
            ("/kick someone".into(), 6)
        );
        assert_eq!(
            accept("/kick someone", 3, "kickall"),
            ("/kickall someone".into(), 9)
        );
        // Text the command does not contain is not the command's to remove.
        assert_eq!(accept("/kix", 3, "kick"), ("/kick x".into(), 6));
    }

    /// A query held while the text changed must neither panic nor splice the
    /// wrong span.
    #[test]
    fn a_query_that_no_longer_matches_the_text_completes_nothing() {
        let query = active_query("look /he", 8).expect("query");
        assert_eq!(complete("look", &query, &command("help", "")), None);
        assert_eq!(complete("look /xy", &query, &command("help", "")), None);
    }

    /// In a group the same command can belong to several bots, so the
    /// completion has to say which one.
    #[test]
    fn a_group_completion_carries_the_bot_username() {
        let moderator = BotCommand {
            command: "kick".into(),
            description: "Remove a member".into(),
            bot_username: "moderator".into(),
        };
        assert_eq!(moderator.typed(), "/kick@moderator");
        let query = active_query("/ki", 3).expect("query");
        let completed = complete("/ki", &query, &moderator).expect("completion");
        assert_eq!(completed.text, "/kick@moderator ");
        assert_eq!(completed.caret, 16);
    }

    /// Arrowing back into a command that already names its bot replaces the
    /// qualifier with the accepted one's, rather than leaving `@bot` behind
    /// as a mention of its own.
    #[test]
    fn an_existing_qualifier_is_replaced_with_the_command() {
        let moderator = BotCommand {
            command: "kick".into(),
            description: String::new(),
            bot_username: "moderator".into(),
        };
        let accept_as = |text: &str, caret: usize, command: &BotCommand| {
            let query = active_query(text, caret).expect("query");
            let completed = complete(text, &query, command).expect("completion");
            let mut edited: Vec<char> = text.chars().collect();
            edited.splice(completed.replaced.clone(), completed.inserted.chars());
            assert_eq!(edited.into_iter().collect::<String>(), completed.text);
            (completed.text, completed.caret)
        };
        assert_eq!(
            accept_as("/kick@bot someone", 3, &moderator),
            ("/kick@moderator someone".into(), 16)
        );
        assert_eq!(
            accept_as("/ki@bot", 3, &moderator),
            ("/kick@moderator ".into(), 16)
        );
        // A command that needs no qualifier drops the old one.
        assert_eq!(
            accept_as("/kick@bot someone", 3, &command("kick", "")),
            ("/kick someone".into(), 6)
        );
        // After a space the `@` starts a mention, which stays.
        assert_eq!(
            accept_as("/ki @bot", 3, &moderator),
            ("/kick@moderator @bot".into(), 16)
        );
        // Text the command does not contain is still not the command's.
        assert_eq!(
            accept_as("/kix@bot", 3, &command("kick", "")),
            ("/kick x@bot".into(), 6)
        );
    }

    /// Completion is character-based, so a caret past a multi-byte character
    /// still lands in the right place.
    #[test]
    fn completion_counts_characters_not_bytes() {
        let query = active_query("héllo /he", 9).expect("query");
        assert_eq!(query.start, 6);
        assert_eq!(accept("héllo /he", 9, "help"), ("héllo /help ".into(), 12));
    }
}
