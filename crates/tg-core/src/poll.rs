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
//! fallback for an option that has not arrived (or makes no sense). TDLib
//! publishes no option for the text lengths, so those are fixed here.

/// Fewer than two options is not a question, it is a statement.
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 10;
pub const MAX_QUESTION_CHARS: usize = 300;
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
    /// `poll_answer_count_max` when the store has it; a value too small to
    /// allow any poll at all is nonsense and falls back to [`MAX_OPTIONS`].
    pub fn validate(&self, max_options: usize) -> Result<(), PollProblem> {
        let max_options = if max_options < MIN_OPTIONS {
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
/// characters dropped, case folded, whitespace collapsed.
fn spoken_key(text: &str) -> String {
    crate::text::sanitize_spoken(text)
        .split_whitespace()
        .flat_map(|word| word.chars().flat_map(char::to_lowercase).chain([' ']))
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
        // A nonsense option value falls back to the default limit rather
        // than refusing every poll with more than two answers.
        assert_eq!(poll.validate(0), Ok(()));
        assert_eq!(poll.validate(1), Ok(()));
        assert_eq!(draft("Which?", &["a", "b"]).validate(0), Ok(()));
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
