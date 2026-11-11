//! The contact list: reading it, adding, editing and removing people, and
//! the contact actions a conversation offers.
//!
//! Every write is answered by TDLib alone; what the list shows afterwards
//! comes from the `updateUser` that follows it, never from what was asked.

use super::*;

/// What saving a new contact by phone number came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportOutcome {
    /// The number belongs to this Telegram account, now a contact.
    Added(UserId),
    /// Nobody on Telegram has the number. TDLib keeps it among the imported
    /// contacts, so the person appears as a contact once they sign up.
    NotOnTelegram,
}

/// What the edit form needs to know about a person that only their full
/// information says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContactDetails {
    /// Whether this account must allow the person to see its phone number
    /// for them to have it (`need_phone_number_privacy_exception`).
    pub needs_phone_sharing: bool,
    /// The private note kept about them (`userFullInfo.note`), plain text.
    pub note: String,
}

impl Session {
    /// The ids of every contact, in TDLib's order.
    pub async fn contact_ids(&self) -> TdResult<Vec<UserId>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getContacts"}))
            .await?;
        Ok(parse_user_ids(&v))
    }

    /// The contacts whose names or usernames match `query`, by TDLib's own
    /// matching, which knows usernames and transliteration.
    pub async fn search_contacts(&self, query: &str, limit: i32) -> TdResult<Vec<UserId>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "searchContacts", "query": query, "limit": limit}))
            .await?;
        Ok(parse_user_ids(&v))
    }

    /// Saves a new contact by phone number. `phone_digits` is the number as
    /// `contacts::phone_digits` leaves it.
    pub async fn import_contact(
        &self,
        phone_digits: &str,
        first_name: &str,
        last_name: &str,
    ) -> TdResult<ImportOutcome> {
        let v = self
            .handle
            .send_raw(import_contact_request(phone_digits, first_name, last_name))
            .await?;
        Ok(parse_import_outcome(&v))
    }

    /// Adds `user` as a contact, or renames one, under the names given.
    /// `note` is the private note to keep about them; `None` leaves the one
    /// they have. `share_phone_number` lets them see this account's number.
    pub async fn save_contact(
        &self,
        user: &User,
        first_name: &str,
        last_name: &str,
        note: Option<&str>,
        share_phone_number: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(save_contact_request(
                user,
                first_name,
                last_name,
                note,
                share_phone_number,
            ))
            .await
            .map(drop)
    }

    pub async fn remove_contacts(&self, user_ids: &[UserId]) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "removeContacts", "user_ids": user_ids}))
            .await
            .map(drop)
    }

    /// What the edit form asks about before it opens.
    pub async fn contact_details(&self, user_id: UserId) -> TdResult<ContactDetails> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getUserFullInfo", "user_id": user_id}))
            .await?;
        Ok(ContactDetails {
            needs_phone_sharing: v["need_phone_number_privacy_exception"]
                .as_bool()
                .unwrap_or(false),
            note: v["note"]["text"].as_str().unwrap_or("").to_owned(),
        })
    }

    /// Lets a mutual contact see this account's phone number: the action
    /// bar's "Share my phone number".
    pub async fn share_phone_number(&self, user_id: UserId) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "sharePhoneNumber", "user_id": user_id}))
            .await
            .map(drop)
    }

    /// Takes the action bar away from a chat without doing what it offers.
    pub async fn remove_chat_action_bar(&self, chat_id: ChatId) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "removeChatActionBar", "chat_id": chat_id}))
            .await
            .map(drop)
    }

    /// The calling code of the country TDLib places this connection in, for
    /// the start of a new contact's number. Empty when it cannot be told.
    pub async fn local_calling_code(&self) -> TdResult<String> {
        let code = self
            .handle
            .send_raw(json!({"@type": "getCountryCode"}))
            .await?;
        let code = code["text"].as_str().unwrap_or("").to_owned();
        if code.is_empty() {
            return Ok(String::new());
        }
        let countries = self
            .handle
            .send_raw(json!({"@type": "getCountries"}))
            .await?;
        Ok(calling_code_of(&countries, &code))
    }

    /// Sends `user`'s card to a chat (`inputMessageContact`).
    pub async fn send_contact(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        user: &User,
    ) -> TdResult<()> {
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                contact_message_content(user),
            ))
            .await
            .map(drop)
    }

    /// Sends a location typed as coordinates (`inputMessageLocation`).
    pub async fn send_location(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        latitude: f64,
        longitude: f64,
    ) -> TdResult<()> {
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessageLocation",
                    "location": {
                        "@type": "location",
                        "latitude": latitude,
                        "longitude": longitude,
                        "horizontal_accuracy": 0.0,
                    },
                }),
            ))
            .await
            .map(drop)
    }

    /// How many numbers this account has imported from address books, on
    /// every device.
    pub async fn imported_contact_count(&self) -> TdResult<i64> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getImportedContactCount"}))
            .await?;
        v["count"]
            .as_i64()
            .ok_or_else(|| TdError::Decode("getImportedContactCount answered no count".into()))
    }

    /// Deletes the imported address-book numbers from the server. The
    /// contact list itself stays as it is.
    pub async fn clear_imported_contacts(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "clearImportedContacts"}))
            .await
            .map(drop)
    }

    /// Whether Telegram suggests the people this account talks to most,
    /// which is TDLib's option `disable_top_chats` turned round.
    pub async fn suggests_frequent_contacts(&self) -> TdResult<bool> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getOption", "name": "disable_top_chats"}))
            .await?;
        parse_top_chats_suggested(&v)
    }

    pub async fn set_suggests_frequent_contacts(&self, suggest: bool) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setOption",
                "name": "disable_top_chats",
                "value": {"@type": "optionValueBoolean", "value": !suggest},
            }))
            .await
            .map(drop)
    }
}

fn parse_user_ids(v: &Value) -> Vec<UserId> {
    v["user_ids"]
        .as_array()
        .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

fn import_contact_request(phone_digits: &str, first_name: &str, last_name: &str) -> Value {
    json!({
        "@type": "importContacts",
        "contacts": [{
            "@type": "importedContact",
            "phone_number": phone_digits,
            "first_name": first_name.trim(),
            "last_name": last_name.trim(),
        }],
    })
}

/// One number in, one id out; 0 is a number nobody on Telegram has.
fn parse_import_outcome(v: &Value) -> ImportOutcome {
    match v["user_ids"].as_array().and_then(|ids| ids.first()) {
        Some(id) if id.as_i64().unwrap_or(0) != 0 => ImportOutcome::Added(id.as_i64().unwrap_or(0)),
        _ => ImportOutcome::NotOnTelegram,
    }
}

fn save_contact_request(
    user: &User,
    first_name: &str,
    last_name: &str,
    note: Option<&str>,
    share_phone_number: bool,
) -> Value {
    let mut contact = json!({
        "@type": "importedContact",
        // Needed only when known, and then the user's own: a number typed
        // here could not change whose contact this is anyway.
        "phone_number": user.phone_number,
        "first_name": first_name.trim(),
        "last_name": last_name.trim(),
    });
    // Absent keeps the note the person has; an empty text clears it.
    if let Some(note) = note {
        contact["note"] = FormattedText::plain(note.trim()).to_json();
    }
    json!({
        "@type": "addContact",
        "user_id": user.id,
        "contact": contact,
        "share_phone_number": share_phone_number,
    })
}

fn contact_message_content(user: &User) -> Value {
    json!({
        "@type": "inputMessageContact",
        "contact": {
            "@type": "contact",
            "phone_number": user.phone_number,
            "first_name": user.first_name,
            "last_name": user.last_name,
            "vcard": "",
            "user_id": user.id,
        },
    })
}

/// The first calling code of the country with this ISO code.
fn calling_code_of(countries: &Value, country_code: &str) -> String {
    countries["countries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|country| {
            country["country_code"]
                .as_str()
                .is_some_and(|code| code.eq_ignore_ascii_case(country_code))
        })
        .and_then(|country| country["calling_codes"].as_array()?.first()?.as_str())
        .unwrap_or("")
        .to_owned()
}

/// The option is false until someone sets it, and TDLib then answers
/// `optionValueEmpty`: suggestions are on. Any other shape is not an answer.
fn parse_top_chats_suggested(v: &Value) -> TdResult<bool> {
    match v["@type"].as_str() {
        Some("optionValueBoolean") => Ok(!v["value"].as_bool().unwrap_or(false)),
        Some("optionValueEmpty") => Ok(true),
        _ => Err(TdError::Decode(
            "disable_top_chats is not a boolean option".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person() -> User {
        User {
            id: 42,
            first_name: "Ada".into(),
            last_name: "Byron".into(),
            phone_number: "447700900123".into(),
            usernames: Vec::new(),
            kind: UserKind::Regular,
            is_online: false,
            presence: UserPresence::Unknown,
            is_premium: false,
            is_contact: false,
            is_mutual_contact: false,
            reads_all_group_messages: false,
        }
    }

    #[test]
    fn a_new_contact_is_imported_by_its_number_with_trimmed_names() {
        let request = import_contact_request("905551234567", " Ada ", " ");
        assert_eq!(request["@type"], "importContacts");
        let contact = &request["contacts"][0];
        assert_eq!(contact["@type"], "importedContact");
        assert_eq!(contact["phone_number"], "905551234567");
        assert_eq!(contact["first_name"], "Ada");
        assert_eq!(contact["last_name"], "");
        // No note: null keeps whatever note the person has.
        assert!(contact.get("note").is_none());
    }

    #[test]
    fn an_import_says_whether_the_number_is_on_telegram() {
        assert_eq!(
            parse_import_outcome(&json!({"user_ids": [77], "importer_count": [0]})),
            ImportOutcome::Added(77)
        );
        assert_eq!(
            parse_import_outcome(&json!({"user_ids": [0], "importer_count": [3]})),
            ImportOutcome::NotOnTelegram
        );
        assert_eq!(
            parse_import_outcome(&json!({"user_ids": []})),
            ImportOutcome::NotOnTelegram
        );
    }

    #[test]
    fn saving_a_contact_names_the_user_and_shares_only_when_asked() {
        let request = save_contact_request(&person(), "Ada", "King", None, true);
        assert_eq!(request["@type"], "addContact");
        assert_eq!(request["user_id"], 42);
        assert_eq!(request["share_phone_number"], true);
        assert_eq!(request["contact"]["phone_number"], "447700900123");
        assert_eq!(request["contact"]["last_name"], "King");
        assert!(request["contact"].get("note").is_none());

        let noted = save_contact_request(&person(), "Ada", "", Some(" met at work "), false);
        assert_eq!(noted["share_phone_number"], false);
        assert_eq!(noted["contact"]["note"]["@type"], "formattedText");
        assert_eq!(noted["contact"]["note"]["text"], "met at work");
    }

    #[test]
    fn a_shared_card_is_the_users_own_record() {
        let content = contact_message_content(&person());
        assert_eq!(content["@type"], "inputMessageContact");
        assert_eq!(content["contact"]["@type"], "contact");
        assert_eq!(content["contact"]["user_id"], 42);
        assert_eq!(content["contact"]["first_name"], "Ada");
        assert_eq!(content["contact"]["vcard"], "");
    }

    #[test]
    fn the_calling_code_is_the_countrys_first() {
        let countries = json!({"countries": [
            {"country_code": "GB", "calling_codes": ["44"]},
            {"country_code": "TR", "calling_codes": ["90", "392"]},
        ]});
        assert_eq!(calling_code_of(&countries, "tr"), "90");
        assert_eq!(calling_code_of(&countries, "US"), "");
    }

    #[test]
    fn frequent_contacts_are_suggested_unless_the_option_says_otherwise() {
        let read = |v: Value| parse_top_chats_suggested(&v).ok();
        assert_eq!(read(json!({"@type": "optionValueEmpty"})), Some(true));
        assert_eq!(
            read(json!({"@type": "optionValueBoolean", "value": false})),
            Some(true)
        );
        assert_eq!(
            read(json!({"@type": "optionValueBoolean", "value": true})),
            Some(false)
        );
        assert_eq!(
            read(json!({"@type": "optionValueString", "value": "x"})),
            None
        );
    }
}
