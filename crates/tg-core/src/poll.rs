//! The poll a user is composing, and whether it is sendable yet.
//!
//! Pure so the dialog can ask "is this valid" on every keystroke without a
//! round trip, and so the answer is the same one the send path uses. TDLib
//! rejects a bad poll with an error the user would only hear *after* the
//! dialog closed; catching it here means the Create button simply stays off
//! and says why.
//!
//! The limits are Telegram's. The answer count is checked against the
//! account's own `poll_answer_count_max` option, with [`MAX_OPTIONS`] as the
//! fallback for an option that has not arrived. TDLib publishes no option
//! for the text lengths, so those are fixed here, as TDLib fixes them.

/// Fewer than two options is not a question, it is a statement.
pub const MIN_OPTIONS: usize = 2;
/// The most answers assumed allowed until the account's
/// `poll_answer_count_max` option arrives; the option, once known, decides.
pub const MAX_OPTIONS: usize = 10;
/// The longest question a user account may send, in Unicode characters
/// (scalar values) — TDLib's `utf8_length`, not bytes and not UTF-16 units.
/// 255 is TDLib's limit for users; only bots may send 300
/// (`MessageContent.cpp`, `MAX_POLL_QUESTION_LENGTH`).
pub const MAX_QUESTION_CHARS: usize = 255;
/// The longest answer, in Unicode characters as [`MAX_QUESTION_CHARS`] counts
/// them (`PollOption.cpp`, `MAX_POLL_OPTION_LENGTH`).
pub const MAX_OPTION_CHARS: usize = 100;

/// Why a poll cannot be sent yet. Ordered by what the user should fix first,
/// which is also the order [`PollDraft::validate`] reports them in — a dialog
/// that names one problem at a time must name the earliest one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollProblem {
    NoQuestion,
    QuestionTooLong,
    TooFewOptions,
    TooManyOptions,
    OptionTooLong,
    DuplicateOption,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PollDraft {
    pub question: String,
    pub options: Vec<String>,
    pub anonymous: bool,
    pub multiple_answers: bool,
}

impl PollDraft {
    /// What will actually be sent: whitespace trimmed, blank options dropped.
    ///
    /// The dialog always shows a spare empty option row so another can be
    /// typed without pressing "Add"; those empties must not count towards the
    /// maximum or fail validation. A row holding only invisible characters (a
    /// zero-width space from a paste) looks and reads as empty, so it counts
    /// as blank too, and so does such a question.
    pub fn normalized(&self) -> PollDraft {
        PollDraft {
            question: if is_blank(&self.question) {
                String::new()
            } else {
                self.question.trim().to_owned()
            },
            options: self
                .options
                .iter()
                .filter(|option| !is_blank(option))
                .map(|option| option.trim().to_owned())
                .collect(),
            anonymous: self.anonymous,
            multiple_answers: self.multiple_answers,
        }
    }

    /// Validates the *normalized* form. `max_options` comes from TDLib's
    /// `poll_answer_count_max` when the store has it; 0, an option not known
    /// at all, falls back to [`MAX_OPTIONS`]. Any other value stands, however
    /// small: TDLib refuses a poll with more answers than the option it holds
    /// (`PollOption::get_poll_options`), so a limit too small for any poll
    /// keeps Create off rather than promising a poll that will be refused.
    pub fn validate(&self, max_options: usize) -> Result<(), PollProblem> {
        let max_options = if max_options == 0 {
            MAX_OPTIONS
        } else {
            max_options
        };
        let draft = self.normalized();
        if draft.question.is_empty() {
            return Err(PollProblem::NoQuestion);
        }
        if draft.question.chars().count() > MAX_QUESTION_CHARS {
            return Err(PollProblem::QuestionTooLong);
        }
        if draft.options.len() < MIN_OPTIONS {
            return Err(PollProblem::TooFewOptions);
        }
        if draft.options.len() > max_options {
            return Err(PollProblem::TooManyOptions);
        }
        if draft
            .options
            .iter()
            .any(|option| option.chars().count() > MAX_OPTION_CHARS)
        {
            return Err(PollProblem::OptionTooLong);
        }
        // Telegram accepts duplicates, but a screen-reader user arrowing
        // through two answers that sound the same cannot tell which one they
        // picked. Refusing is kinder than sending an unanswerable poll, so the
        // comparison is of what is heard: case, invisible characters and runs
        // of spaces are not.
        let mut heard = std::collections::HashSet::with_capacity(draft.options.len());
        for option in &draft.options {
            if !heard.insert(spoken_key(option)) {
                return Err(PollProblem::DuplicateOption);
            }
        }
        Ok(())
    }
}

/// Whether `text` has nothing a reader would see or hear.
fn is_blank(text: &str) -> bool {
    crate::text::sanitize_spoken(text).trim().is_empty()
}

/// `text` as a screen reader says it, for telling answers apart: invisible
/// characters dropped, canonically equivalent spellings made one (NFC, so a
/// precomposed `é` and `e` with a combining accent are the same letter, as
/// they sound), lower-cased with both Greek sigmas as one, whitespace
/// collapsed.
///
/// Canonical equivalence only, not compatibility (NFKC): that would make
/// `x²` and `x2` one answer, and they are read differently.
fn spoken_key(text: &str) -> String {
    const NFC: icu_normalizer::ComposingNormalizerBorrowed<'static> =
        icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    NFC.normalize(&crate::text::sanitize_spoken(text))
        .split_whitespace()
        .flat_map(|word| word.chars().flat_map(crate::text::fold_case).chain([' ']))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(question: &str, options: &[&str]) -> PollDraft {
        PollDraft {
            question: question.into(),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            anonymous: true,
            multiple_answers: false,
        }
    }

    #[test]
    fn a_two_option_poll_is_valid() {
        assert_eq!(
            draft("Tea or coffee?", &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Ok(())
        );
    }

    /// The dialog keeps a spare blank row; it must not be mistaken for an
    /// answer nobody typed.
    #[test]
    fn blank_and_padded_options_are_dropped_before_counting() {
        let draft = draft("Tea or coffee?", &["  Tea ", "Coffee", "   ", ""]);
        assert_eq!(draft.normalized().options, vec!["Tea", "Coffee"]);
        assert_eq!(draft.validate(MAX_OPTIONS), Ok(()));
    }

    #[test]
    fn a_question_is_required() {
        assert_eq!(
            draft("   ", &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Err(PollProblem::NoQuestion)
        );
    }

    #[test]
    fn fewer_than_two_answers_is_refused() {
        assert_eq!(
            draft("Tea?", &["Tea"]).validate(MAX_OPTIONS),
            Err(PollProblem::TooFewOptions)
        );
        assert_eq!(
            draft("Tea?", &[]).validate(MAX_OPTIONS),
            Err(PollProblem::TooFewOptions)
        );
    }

    #[test]
    fn the_server_limit_wins_when_the_store_knows_it() {
        let options: Vec<String> = (0..5).map(|i| format!("Option {i}")).collect();
        let poll = PollDraft {
            question: "Which?".into(),
            options,
            ..PollDraft::default()
        };
        assert_eq!(poll.validate(10), Ok(()));
        assert_eq!(poll.validate(4), Err(PollProblem::TooManyOptions));
        // An option not known at all falls back to the default limit.
        assert_eq!(poll.validate(0), Ok(()));
        assert_eq!(draft("Which?", &["a", "b"]).validate(0), Ok(()));
        // A known limit stands however small, because TDLib holds every
        // poll to it: Create stays off rather than sending a refused poll.
        assert_eq!(poll.validate(1), Err(PollProblem::TooManyOptions));
        assert_eq!(
            draft("Which?", &["a", "b"]).validate(1),
            Err(PollProblem::TooManyOptions)
        );
    }

    /// A user's question may be 255 characters; 300 is the bots' limit,
    /// and TDLib refuses a longer one from a user.
    #[test]
    fn the_question_limit_is_the_one_for_users() {
        let at_limit = "q".repeat(255);
        assert_eq!(
            draft(&at_limit, &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Ok(())
        );
        let over = "q".repeat(256);
        assert_eq!(
            draft(&over, &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Err(PollProblem::QuestionTooLong)
        );
    }

    /// Characters, as TDLib counts them, not UTF-16 units: a question of
    /// emoji outside the Basic Multilingual Plane is as long as its count.
    #[test]
    fn length_is_counted_in_characters_as_tdlib_counts_it() {
        let emoji = "😀".repeat(MAX_QUESTION_CHARS);
        assert_eq!(
            draft(&emoji, &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Ok(())
        );
        let emoji_option = "😀".repeat(MAX_OPTION_CHARS);
        assert_eq!(
            draft("Which?", &["Tea", &emoji_option]).validate(MAX_OPTIONS),
            Ok(())
        );
    }

    /// The same letter written precomposed or with a combining accent is
    /// one answer, because it is one sound; compatibility forms are not
    /// merged, because they are read differently.
    #[test]
    fn canonically_equivalent_answers_are_duplicates() {
        assert_eq!(
            draft("Which?", &["Caf\u{e9}", "Cafe\u{301}"]).validate(MAX_OPTIONS),
            Err(PollProblem::DuplicateOption)
        );
        assert_eq!(
            draft("Which?", &["x\u{b2}", "x2"]).validate(MAX_OPTIONS),
            Ok(())
        );
    }

    #[test]
    fn over_long_text_is_refused_by_characters_not_bytes() {
        let long_question = "é".repeat(MAX_QUESTION_CHARS + 1);
        assert_eq!(
            draft(&long_question, &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Err(PollProblem::QuestionTooLong)
        );
        let long_option = "é".repeat(MAX_OPTION_CHARS + 1);
        assert_eq!(
            draft("Which?", &["Tea", &long_option]).validate(MAX_OPTIONS),
            Err(PollProblem::OptionTooLong)
        );
        // Exactly at the limit is fine.
        let exact = "é".repeat(MAX_OPTION_CHARS);
        assert_eq!(
            draft("Which?", &["Tea", &exact]).validate(MAX_OPTIONS),
            Ok(())
        );
    }

    /// Two answers that read the same are indistinguishable to a screen
    /// reader, so the poll is refused rather than sent unanswerable.
    #[test]
    fn duplicate_answers_are_refused() {
        assert_eq!(
            draft("Which?", &["Tea", "Coffee", " Tea "]).validate(MAX_OPTIONS),
            Err(PollProblem::DuplicateOption)
        );
        for twin in ["tea", "TEA", "T\u{200B}ea", "Tea\u{FEFF}"] {
            assert_eq!(
                draft("Which?", &["Tea", twin]).validate(MAX_OPTIONS),
                Err(PollProblem::DuplicateOption),
                "{twin:?}"
            );
        }
        assert_eq!(
            draft("Which?", &["Green tea", "green  TEA"]).validate(MAX_OPTIONS),
            Err(PollProblem::DuplicateOption)
        );
        assert_eq!(
            draft("Which?", &["Tea", "Teas"]).validate(MAX_OPTIONS),
            Ok(())
        );
    }

    /// A row of nothing but zero-width characters reads as empty, so it is
    /// not an answer, and such a question is no question.
    #[test]
    fn invisible_only_text_is_blank() {
        let poll = draft("Which?", &["Tea", "Coffee", "\u{200B}\u{2060}", "\u{FEFF}"]);
        assert_eq!(poll.normalized().options, vec!["Tea", "Coffee"]);
        assert_eq!(
            draft("\u{200B} ", &["Tea", "Coffee"]).validate(MAX_OPTIONS),
            Err(PollProblem::NoQuestion)
        );
    }

    /// The earliest problem is the one reported, so fixing what the dialog
    /// says always makes progress.
    #[test]
    fn problems_are_reported_in_repair_order() {
        assert_eq!(
            draft("", &["Tea"]).validate(MAX_OPTIONS),
            Err(PollProblem::NoQuestion)
        );
        assert_eq!(
            draft("Which?", &["Tea"]).validate(MAX_OPTIONS),
            Err(PollProblem::TooFewOptions)
        );
    }
}
