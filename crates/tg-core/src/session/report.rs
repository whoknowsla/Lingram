//! Reporting to Telegram's moderators: the TDLib boundary of
//! [`crate::report`].

use super::*;
use crate::report::{ReportChatResult, ReportRequest};

impl Session {
    /// One step of the `reportChat` walk.
    ///
    /// The whole shape of the walk is the server's — this only carries the
    /// request over and hands the answer back to [`crate::report::ReportFlow`].
    /// An answer this client does not recognise is an error rather than a
    /// success: the alternative is telling the user a report was filed when
    /// nothing is known to have happened.
    pub async fn report_chat(
        &self,
        chat_id: ChatId,
        request: &ReportRequest,
    ) -> TdResult<ReportChatResult> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "reportChat",
                "chat_id": chat_id,
                "option_id": crate::waveform::base64(&request.option_id),
                "message_ids": request.message_ids,
                "text": crate::report::clamp_report_text(&request.text),
            }))
            .await?;
        ReportChatResult::parse(&response).ok_or_else(|| {
            TdError::Decode(format!(
                "reportChat answered with an unsupported or unparsable result: {}",
                response["@type"].as_str().unwrap_or("(no type)")
            ))
        })
    }
}
