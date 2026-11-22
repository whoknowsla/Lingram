//! How Telegram Premium's features, limits and prices are said.

use tg_i18n::t;

/// One feature as a whole sentence, "Title. What it does.", or `None` for a
/// kind this client has no words for — a new feature is left out rather
/// than read as its constructor name.
pub fn premium_feature_sentence(kind: &str) -> Option<String> {
    let sentence = match kind {
        "premiumFeatureIncreasedLimits" => t!("premium-feature-limits"),
        "premiumFeatureIncreasedUploadFileSize" => t!("premium-feature-upload"),
        "premiumFeatureImprovedDownloadSpeed" => t!("premium-feature-download"),
        "premiumFeatureVoiceRecognition" => t!("premium-feature-voice"),
        "premiumFeatureDisabledAds" => t!("premium-feature-ads"),
        "premiumFeatureUniqueReactions" => t!("premium-feature-reactions"),
        "premiumFeatureUniqueStickers" => t!("premium-feature-stickers"),
        "premiumFeatureCustomEmoji" => t!("premium-feature-emoji"),
        "premiumFeatureAdvancedChatManagement" => t!("premium-feature-chat-management"),
        "premiumFeatureProfileBadge" => t!("premium-feature-badge"),
        "premiumFeatureEmojiStatus" => t!("premium-feature-emoji-status"),
        "premiumFeatureAnimatedProfilePhoto" => t!("premium-feature-profile-video"),
        "premiumFeatureForumTopicIcon" => t!("premium-feature-topic-icons"),
        "premiumFeatureRealTimeChatTranslation" => t!("premium-feature-translation"),
        "premiumFeatureUpgradedStories" => t!("premium-feature-stories"),
        "premiumFeatureChatBoost" => t!("premium-feature-boosts"),
        "premiumFeatureAccentColor" => t!("premium-feature-colors"),
        "premiumFeatureBackgroundForBoth" => t!("premium-feature-wallpapers"),
        "premiumFeatureSavedMessagesTags" => t!("premium-feature-tags"),
        "premiumFeatureMessagePrivacy" => t!("premium-feature-message-privacy"),
        "premiumFeatureLastSeenTimes" => t!("premium-feature-last-seen"),
        "premiumFeatureBusiness" => t!("premium-feature-business"),
        "premiumFeatureMessageEffects" => t!("premium-feature-effects"),
        "premiumFeatureChecklists" => t!("premium-feature-checklists"),
        "premiumFeaturePaidMessages" => t!("premium-feature-paid-messages"),
        "premiumFeatureProtectPrivateChatContent" => t!("premium-feature-protect"),
        "premiumFeatureTextComposition" => t!("premium-feature-ai"),
        "premiumFeatureRichMessages" => t!("premium-feature-formatting"),
        _ => return None,
    };
    Some(sentence)
}

/// A limit Premium raises, "Pinned chats: 5, with Premium 10", or `None`
/// for a kind this client has no words for.
pub fn premium_limit_sentence(
    kind: &str,
    default_value: i32,
    premium_value: i32,
) -> Option<String> {
    let name = match kind {
        "premiumLimitTypeSupergroupCount" => t!("premium-limit-groups"),
        "premiumLimitTypePinnedChatCount" => t!("premium-limit-pinned"),
        "premiumLimitTypeCreatedPublicChatCount" => t!("premium-limit-public-links"),
        "premiumLimitTypeSavedAnimationCount" => t!("premium-limit-gifs"),
        "premiumLimitTypeFavoriteStickerCount" => t!("premium-limit-stickers"),
        "premiumLimitTypeChatFolderCount" => t!("premium-limit-folders"),
        "premiumLimitTypeChatFolderChosenChatCount" => t!("premium-limit-folder-chats"),
        "premiumLimitTypePinnedArchivedChatCount" => t!("premium-limit-pinned-archived"),
        "premiumLimitTypePinnedSavedMessagesTopicCount" => t!("premium-limit-saved-topics"),
        "premiumLimitTypeMessageTextLength" => t!("premium-limit-message-length"),
        "premiumLimitTypeCaptionLength" => t!("premium-limit-caption-length"),
        "premiumLimitTypeBioLength" => t!("premium-limit-bio-length"),
        "premiumLimitTypeChatFolderInviteLinkCount" => t!("premium-limit-folder-links"),
        "premiumLimitTypeShareableChatFolderCount" => t!("premium-limit-shared-folders"),
        "premiumLimitTypeActiveStoryCount" => t!("premium-limit-stories"),
        "premiumLimitTypeSimilarChatCount" => t!("premium-limit-similar-chats"),
        "premiumLimitTypeOwnedBotCount" => t!("premium-limit-bots"),
        _ => return None,
    };
    Some(t!(
        "premium-limit-sentence",
        name = name,
        normal = default_value,
        premium = premium_value
    ))
}

/// The subscribe button for one way to pay: its length, price and saving.
pub fn premium_option_label(month_count: i32, price: &str, discount_percentage: i32) -> String {
    let base = t!("premium-subscribe", months = month_count, price = price);
    if discount_percentage > 0 {
        format!(
            "{base}, {}",
            t!("premium-discount", percent = discount_percentage)
        )
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_and_limits_are_whole_sentences_and_unknown_kinds_are_left_out() {
        assert!(premium_feature_sentence("premiumFeatureVoiceRecognition")
            .unwrap()
            .contains('.'));
        assert_eq!(
            premium_feature_sentence("premiumFeatureFromTheFuture"),
            None
        );
        assert_eq!(
            premium_limit_sentence("premiumLimitTypePinnedChatCount", 5, 10).as_deref(),
            Some("Pinned chats: 5, with Premium 10")
        );
        assert_eq!(premium_limit_sentence("premiumLimitTypeNew", 1, 2), None);
        assert_eq!(
            premium_option_label(12, "47.99 USD", 20),
            "Subscribe for 12 months, 47.99 USD, 20 percent off"
        );
        assert_eq!(
            premium_option_label(1, "4.99 USD", 0),
            "Subscribe for 1 month, 4.99 USD"
        );
    }
}
