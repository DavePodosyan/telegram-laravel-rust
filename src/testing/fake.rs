use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use frankenstein::types::{BotFullInfo, Chat, ChatType, Message};
use serde_json::{Value, json};

use crate::client::{Call, Client, Transport, api_error};
use crate::config::TelegramConfig;
use crate::telegram::Telegram;

/// Methods whose successful response is `true`.
const BOOL_METHODS: &[&str] = &[
    "addStickerToSet",
    "answerCallbackQuery",
    "answerChatJoinRequestQuery",
    "answerInlineQuery",
    "answerPreCheckoutQuery",
    "answerShippingQuery",
    "answerWidgetQuery",
    "approveChatJoinRequest",
    "approveSuggestedPost",
    "banChatMember",
    "banChatSenderChat",
    "close",
    "closeForumTopic",
    "closeGeneralForumTopic",
    "convertGiftToStars",
    "createNewStickerSet",
    "declineChatJoinRequest",
    "declineSuggestedPost",
    "deleteAllMessageReactions",
    "deleteBusinessAccountGift",
    "deleteBusinessMessages",
    "deleteChatPhoto",
    "deleteChatStickerSet",
    "deleteEphemeralMessage",
    "deleteForumTopic",
    "deleteMessage",
    "deleteMessageReaction",
    "deleteMessages",
    "deleteMyCommands",
    "deleteStickerFromSet",
    "deleteStickerSet",
    "deleteStory",
    "deleteWebhook",
    "editEphemeralMessageCaption",
    "editEphemeralMessageMedia",
    "editEphemeralMessageReplyMarkup",
    "editEphemeralMessageText",
    "editForumTopic",
    "editGeneralForumTopic",
    "editMessageWidgetData",
    "editSharedWidgetData",
    "editUserStarSubscription",
    "giftPremiumSubscription",
    "hideGeneralForumTopic",
    "leaveChat",
    "logOut",
    "pinChatMessage",
    "promoteChatMember",
    "readBusinessMessage",
    "refundStarPayment",
    "removeBusinessAccountProfilePhoto",
    "removeChatVerification",
    "removeMyProfilePhoto",
    "removeUserVerification",
    "reopenForumTopic",
    "reopenGeneralForumTopic",
    "replaceStickerInSet",
    "restrictChatMember",
    "sendChatAction",
    "sendChatJoinRequestWebApp",
    "sendGift",
    "sendMessageDraft",
    "sendRichMessageDraft",
    "setBusinessAccountBio",
    "setBusinessAccountGiftSettings",
    "setBusinessAccountName",
    "setBusinessAccountProfilePhoto",
    "setBusinessAccountUsername",
    "setChatAdministratorCustomTitle",
    "setChatDescription",
    "setChatMemberTag",
    "setChatMenuButton",
    "setChatPermissions",
    "setChatPhoto",
    "setChatStickerSet",
    "setChatTitle",
    "setCustomEmojiStickerSetThumbnail",
    "setManagedBotAccessSettings",
    "setMessageReaction",
    "setMyCommands",
    "setMyDefaultAdministratorRights",
    "setMyDescription",
    "setMyName",
    "setMyProfilePhoto",
    "setMySettings",
    "setMyShortDescription",
    "setPassportDataErrors",
    "setStickerEmojiList",
    "setStickerKeywords",
    "setStickerMaskPosition",
    "setStickerPositionInSet",
    "setStickerSetThumbnail",
    "setStickerSetTitle",
    "setUserEmojiStatus",
    "setWebhook",
    "transferBusinessAccountStars",
    "transferGift",
    "unbanChatMember",
    "unbanChatSenderChat",
    "unhideGeneralForumTopic",
    "unpinAllChatMessages",
    "unpinAllForumTopicMessages",
    "unpinAllGeneralForumTopicMessages",
    "unpinChatMessage",
    "upgradeGift",
    "verifyChat",
    "verifyUser",
];

const MESSAGE_METHODS: &[&str] = &[
    "sendMessage",
    "forwardMessage",
    "sendPhoto",
    "sendAudio",
    "sendDocument",
    "sendVideo",
    "sendAnimation",
    "sendVoice",
    "sendVideoNote",
    "sendSticker",
    "sendLocation",
    "sendVenue",
    "sendContact",
    "sendPoll",
    "sendDice",
    "sendInvoice",
    "editMessageText",
    "editMessageCaption",
    "editMessageMedia",
    "editMessageReplyMarkup",
];

/// A request the fake received.
#[derive(Clone, Debug)]
pub struct SentCall {
    pub bot: String,
    pub method: String,
    pub params: Value,
}

#[derive(Default)]
pub(crate) struct FakeState {
    sent: Mutex<Vec<SentCall>>,
    responses: Mutex<HashMap<String, Value>>,
    next_message_id: Mutex<i32>,
}

impl FakeState {
    fn record(&self, bot: &str, call: &Call) {
        self.sent.lock().unwrap().push(SentCall {
            bot: bot.to_owned(),
            method: call.method.clone(),
            params: call.params.clone(),
        });
    }

    fn next_message_id(&self) -> i32 {
        let mut id = self.next_message_id.lock().unwrap();
        *id += 1;
        *id
    }

    pub(crate) fn sent(&self) -> Vec<SentCall> {
        self.sent.lock().unwrap().clone()
    }

    fn result(&self, bot: &str, call: &Call) -> Result<Value, frankenstein::Error> {
        let method = call.method.as_str();

        if let Some(result) = self.responses.lock().unwrap().get(method) {
            return Ok(result.clone());
        }

        if call.internal && method == "getMe" {
            return Ok(to_value(&bot_info(bot)));
        }

        if BOOL_METHODS.contains(&method) {
            return Ok(Value::Bool(true));
        }

        if MESSAGE_METHODS.contains(&method) {
            return Ok(to_value(&self.message(&call.params)));
        }

        Err(api_error(&format!(
            "The Telegram fake has no response for `{method}`. Set one with telegram.respond(\"{method}\", json!({{ … }}))."
        )))
    }

    fn message(&self, params: &Value) -> Message {
        let chat = Chat::builder()
            .id(params["chat_id"].as_i64().unwrap_or(0))
            .type_field(ChatType::Private)
            .build();
        let date = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());

        Message::builder()
            .message_id(self.next_message_id())
            .date(date)
            .chat(chat)
            .maybe_text(params["text"].as_str().map(str::to_owned))
            .build()
    }
}

fn bot_info(bot: &str) -> BotFullInfo {
    BotFullInfo::builder()
        .id(1)
        .is_bot(true)
        .first_name("Test Bot")
        .username(format!("{bot}_test_bot"))
        .can_join_groups(true)
        .can_read_all_group_messages(false)
        .supports_guest_queries(false)
        .supports_inline_queries(false)
        .needs_inline_query_location(false)
        .can_connect_to_business(false)
        .has_main_web_app(false)
        .has_topics_enabled(false)
        .allows_users_to_create_topics(false)
        .has_topic_sidebar(false)
        .can_manage_bots(false)
        .supports_join_request_queries(false)
        .build()
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("frankenstein types serialize")
}

struct FakeTransport {
    state: Arc<FakeState>,
}

#[async_trait]
impl Transport for FakeTransport {
    async fn call(&self, bot: &str, call: Call) -> Result<Value, frankenstein::Error> {
        if !call.internal {
            self.state.record(bot, &call);
        }

        let result = self.state.result(bot, &call)?;

        Ok(json!({ "ok": true, "result": result }))
    }
}

impl Telegram {
    /// A `Telegram` that records requests instead of sending them.
    ///
    /// It reads the registered bots from the test application's configuration, so create the
    /// application first, then `app.swap(Telegram::fake())`.
    ///
    /// # Panics
    ///
    /// Panics outside a `#[laravel::test]`.
    pub fn fake() -> Telegram {
        assert!(
            laravel::context::Context::current().is_some(),
            "Telegram::fake() needs the test application. Call it inside a #[laravel::test]."
        );

        let state = Arc::new(FakeState::default());
        let config = laravel::config();

        Telegram::assemble(config.section::<TelegramConfig>(), Some(Arc::clone(&state)), |bot| {
            let transport = Arc::new(FakeTransport {
                state: Arc::clone(&state),
            });

            Client::new(
                &bot.name,
                transport,
                bot.username().map(str::to_owned),
                Some(Arc::clone(&state)),
            )
        })
    }

    /// Sets the `result` the fake returns for `method`.
    pub fn respond(&self, method: &str, result: Value) {
        if let Some(state) = &self.fake {
            state.responses.lock().unwrap().insert(method.to_owned(), result);
        }
    }

    /// The requests sent to `method` through any bot.
    pub fn sent(&self, method: &str) -> Vec<SentCall> {
        let Some(state) = &self.fake else {
            return Vec::new();
        };

        state.sent().into_iter().filter(|call| call.method == method).collect()
    }
}
