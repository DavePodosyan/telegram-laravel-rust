use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use frankenstein::response::{ErrorResponse, ResponseParameters};
use frankenstein::types::{BotFullInfo, Chat, ChatType, Message};
use serde_json::{Value, json};

use crate::client::{Call, Client, Transport, api_error};
use crate::config::TelegramConfig;
use crate::pacing::{self, Waiter};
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
    "editMessageLiveLocation",
    "stopMessageLiveLocation",
    "editMessageChecklist",
    "sendRichMessage",
    "sendLivePhoto",
    "sendPaidMedia",
    "sendChecklist",
    "sendWidget",
    "sendSharedWidget",
    "sendGame",
    "setGameScore",
];

/// A request the fake received.
#[derive(Clone, Debug)]
pub struct SentCall {
    pub bot: String,
    pub method: String,
    pub params: Value,
}

/// A message the fake sent, with the callback data of its inline keyboard's buttons as it stands now.
struct SentMessage {
    bot: String,
    chat_id: i64,
    topic_id: Option<i32>,
    message_id: i32,
    text: Option<String>,
    buttons: Vec<String>,
}

/// A Telegram error the fake answers with: `error_code`, `description` and maybe `retry_after`,
/// for every call, or for the next `times` calls.
#[derive(Clone)]
struct Failure {
    code: u16,
    description: String,
    retry_after: Option<u16>,
    times: Option<usize>,
}

/// The message a test's button press lands on.
pub(crate) struct Tapped {
    pub message_id: i32,
    pub text: Option<String>,
}

#[derive(Default)]
pub(crate) struct FakeState {
    sent: Mutex<Vec<SentCall>>,
    responses: Mutex<HashMap<String, Value>>,
    /// Failures by method, for one bot (`Some`) or every bot (`None`).
    failures: Mutex<HashMap<(Option<String>, String), Failure>>,
    next_message_id: Mutex<i32>,
    messages: Mutex<Vec<SentMessage>>,
    /// Updates waiting for a bot's `getUpdates`, by bot.
    queued: Mutex<Vec<(String, Value)>>,
    /// The files `Telegram::file` registered, by file id.
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// The waits of the paced fake, in order.
    waits: Mutex<Vec<Duration>>,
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

    /// Queues `update` for the bot's next `getUpdates`.
    pub(crate) fn enqueue(&self, bot: &str, update: Value) {
        self.queued.lock().unwrap().push((bot.to_owned(), update));
    }

    /// The bot's queued updates from `offset` on, as Telegram answers `getUpdates`. An offset
    /// confirms, and forgets, the updates before it.
    fn updates(&self, bot: &str, params: &Value) -> Value {
        let mut queued = self.queued.lock().unwrap();
        let id = |update: &Value| update["update_id"].as_i64().unwrap_or_default();

        if let Some(offset) = params["offset"].as_i64() {
            queued.retain(|(owner, update)| owner != bot || id(update) >= offset);
        }

        let limit = params["limit"].as_u64().map_or(usize::MAX, |limit| limit as usize);
        let updates = queued
            .iter()
            .filter(|(owner, _)| owner == bot)
            .map(|(_, update)| update.clone())
            .take(limit)
            .collect();

        Value::Array(updates)
    }

    /// The recorded calls to `method`, for one bot or all of them.
    fn calls(&self, bot: Option<&str>, method: &str) -> Vec<SentCall> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.method == method && bot.is_none_or(|bot| call.bot == bot))
            .cloned()
            .collect()
    }

    fn assert_sent(&self, bot: Option<&str>, method: &str, matches: impl Fn(&Value) -> bool) {
        if !self.calls(bot, method).iter().any(|call| matches(&call.params)) {
            self.fail(
                bot,
                format!("to send `{method}` matching the check, but it wasn't sent."),
            );
        }
    }

    fn assert_sent_times(&self, bot: Option<&str>, method: &str, times: usize) {
        let actual = self.calls(bot, method).len();

        if actual != times {
            self.fail(
                bot,
                format!("to send `{method}` {times} time(s), but it was sent {actual} time(s)."),
            );
        }
    }

    fn assert_not_sent(&self, bot: Option<&str>, method: &str) {
        let actual = self.calls(bot, method).len();

        if actual > 0 {
            self.fail(
                bot,
                format!("not to send `{method}`, but it was sent {actual} time(s)."),
            );
        }
    }

    fn assert_sent_in_order(&self, bot: Option<&str>, methods: &[&str]) {
        let calls = self.in_scope(bot);
        let mut sent = calls.iter().map(|call| call.method.as_str());

        if !methods.iter().all(|method| sent.any(|sent| sent == *method)) {
            let order: Vec<_> = methods.iter().map(|method| format!("`{method}`")).collect();

            self.fail(
                bot,
                format!("to send {} in that order, but it didn't.", order.join(", ")),
            );
        }
    }

    fn assert_nothing_sent(&self, bot: Option<&str>) {
        let actual = self.in_scope(bot).len();

        if actual > 0 {
            self.fail(bot, format!("to send nothing, but it made {actual} call(s)."));
        }
    }

    fn assert_approved(&self, bot: Option<&str>) {
        if !self.answers(bot).any(|params| params["ok"] == true) {
            self.fail(bot, "to approve a pre-checkout query, but it didn't.".to_owned());
        }
    }

    fn assert_declined(&self, bot: Option<&str>, reason: &str) {
        if !self
            .answers(bot)
            .any(|params| params["ok"] == false && params["error_message"] == reason)
        {
            self.fail(
                bot,
                format!("to decline a pre-checkout query with \"{reason}\", but it didn't."),
            );
        }
    }

    fn assert_answered_inline(&self, bot: Option<&str>, matches: impl Fn(&Value) -> bool) {
        if !self
            .calls(bot, "answerInlineQuery")
            .iter()
            .any(|call| matches(&call.params))
        {
            self.fail(
                bot,
                "to answer an inline query matching the check, but it didn't.".to_owned(),
            );
        }
    }

    fn assert_not_answered_inline(&self, bot: Option<&str>) {
        let answered = self.calls(bot, "answerInlineQuery").len();

        if answered > 0 {
            self.fail(bot, format!("to answer no inline query, but it answered {answered}."));
        }
    }

    /// The params of every `answerPreCheckoutQuery`.
    fn answers(&self, bot: Option<&str>) -> impl Iterator<Item = Value> {
        self.calls(bot, "answerPreCheckoutQuery")
            .into_iter()
            .map(|call| call.params)
    }

    fn in_scope(&self, bot: Option<&str>) -> Vec<SentCall> {
        let sent = self.sent.lock().unwrap();

        sent.iter()
            .filter(|call| bot.is_none_or(|bot| call.bot == bot))
            .cloned()
            .collect()
    }

    fn fail(&self, bot: Option<&str>, expectation: String) -> ! {
        let who = bot.map_or("the Telegram bot".to_owned(), |bot| format!("the `{bot}` bot"));
        let calls = self.in_scope(bot);

        let listing = if calls.is_empty() {
            "Calls made: none".to_owned()
        } else {
            let lines: Vec<_> = calls
                .iter()
                .map(|call| format!("  {}: {} {}", call.bot, call.method, call.params))
                .collect();

            format!("Calls made:\n{}", lines.join("\n"))
        };

        panic!("Expected {who} {expectation}\n\n{listing}");
    }

    fn fail_with(&self, bot: Option<&str>, method: &str, code: u16, description: &str) {
        let failure = Failure {
            code,
            description: description.to_owned(),
            retry_after: None,
            times: None,
        };

        self.set_failure(bot, method, failure);
    }

    fn fail_with_retry_after(&self, bot: Option<&str>, method: &str, retry_after: u32, times: usize) {
        let retry_after = u16::try_from(retry_after).unwrap_or(u16::MAX);
        let failure = Failure {
            code: 429,
            description: format!("Too Many Requests: retry after {retry_after}"),
            retry_after: Some(retry_after),
            times: Some(times),
        };

        if times > 0 {
            self.set_failure(bot, method, failure);
        }
    }

    fn set_failure(&self, bot: Option<&str>, method: &str, failure: Failure) {
        self.failures
            .lock()
            .unwrap()
            .insert((bot.map(str::to_owned), method.to_owned()), failure);
    }

    /// The failure set for `method` on this bot, else on every bot, using up one of its times.
    fn take_failure(&self, bot: &str, method: &str) -> Option<Failure> {
        let mut failures = self.failures.lock().unwrap();
        let key = [Some(bot.to_owned()), None]
            .into_iter()
            .map(|bot| (bot, method.to_owned()))
            .find(|key| failures.contains_key(key))?;
        let failure = failures.get_mut(&key)?;
        let taken = failure.clone();

        if let Some(times) = &mut failure.times {
            *times -= 1;
            if *times == 0 {
                failures.remove(&key);
            }
        }

        Some(taken)
    }

    fn record_wait(&self, duration: Duration) {
        self.waits.lock().unwrap().push(duration);
    }

    fn waits(&self) -> Vec<Duration> {
        self.waits.lock().unwrap().clone()
    }

    fn assert_waited(&self, at_least: Duration) {
        let waits = self.waits();

        if !waits.iter().any(|wait| *wait >= at_least) {
            panic!("Expected the Telegram fake to wait at least {at_least:?}, but it waited: {waits:?}");
        }
    }

    fn file_info(&self, params: &Value) -> Result<Value, frankenstein::Error> {
        let id = params["file_id"].as_str().unwrap_or_default();
        let files = self.files.lock().unwrap();

        match files.get(id) {
            Some(bytes) => Ok(json!({
                "file_id": id,
                "file_unique_id": format!("unique-{id}"),
                "file_size": bytes.len(),
                "file_path": format!("{FILE_PATH_PREFIX}{id}"),
            })),
            None => Err(refusal(400, "Bad Request: invalid file_id")),
        }
    }

    fn file_bytes(&self, file_path: &str) -> Result<Vec<u8>, frankenstein::Error> {
        file_path
            .strip_prefix(FILE_PATH_PREFIX)
            .and_then(|id| self.files.lock().unwrap().get(id).cloned())
            .ok_or_else(|| refusal(0, "Telegram couldn't serve the file (HTTP 404)."))
    }

    fn result(&self, bot: &str, call: &Call) -> Result<Value, frankenstein::Error> {
        let method = call.method.as_str();

        if let Some(failure) = self.take_failure(bot, method) {
            return Err(frankenstein::Error::Api(ErrorResponse {
                ok: false,
                description: failure.description,
                error_code: failure.code.into(),
                parameters: failure.retry_after.map(|retry_after| ResponseParameters {
                    migrate_to_chat_id: None,
                    retry_after: Some(retry_after),
                }),
            }));
        }

        if let Some(result) = self.responses.lock().unwrap().get(method) {
            return Ok(result.clone());
        }

        match method {
            "getUpdates" => return Ok(self.updates(bot, &call.params)),
            "getFile" => return self.file_info(&call.params),
            "getWebhookInfo" => {
                return Ok(json!({ "url": "", "has_custom_certificate": false, "pending_update_count": 0 }));
            }
            _ => {}
        }

        if call.internal && method == "getMe" {
            return Ok(to_value(&bot_info(bot)));
        }

        if BOOL_METHODS.contains(&method) {
            if method == "deleteMessage" || method == "deleteMessages" {
                self.forget(bot, &call.params);
            }

            return Ok(Value::Bool(true));
        }

        if MESSAGE_METHODS.contains(&method) {
            let edited = is_edit(method)
                .then(|| call.params["message_id"].as_i64())
                .flatten()
                .and_then(|id| i32::try_from(id).ok());

            let message = match edited {
                Some(message_id) => self.edit(bot, message_id, &call.params),
                None => self.send(bot, &call.params),
            };

            return Ok(to_value(&message));
        }

        match method {
            "copyMessage" => return Ok(json!({ "message_id": self.next_message_id() })),
            "copyMessages" | "forwardMessages" => {
                let ids: Vec<_> = items(&call.params, "message_ids")
                    .map(|_| json!({ "message_id": self.next_message_id() }))
                    .collect();

                return Ok(Value::Array(ids));
            }
            "sendMediaGroup" => {
                let chat_id = json!({ "chat_id": call.params["chat_id"] });
                let messages: Vec<_> = items(&call.params, "media")
                    .map(|_| to_value(&self.send(bot, &chat_id)))
                    .collect();

                return Ok(Value::Array(messages));
            }
            _ => {}
        }

        Err(api_error(&format!(
            "The Telegram fake has no response for `{method}`. Call telegram.respond with `{method}` and the result JSON before this request."
        )))
    }

    /// A new message in the params' chat, remembered with its keyboard.
    fn send(&self, bot: &str, params: &Value) -> Message {
        let message_id = self.next_message_id();
        let text = params["text"].as_str().map(str::to_owned);

        self.messages.lock().unwrap().push(SentMessage {
            bot: bot.to_owned(),
            chat_id: chat_id(params),
            topic_id: topic_id(params),
            message_id,
            text: text.clone(),
            buttons: buttons(params),
        });

        message(params, message_id, text)
    }

    /// The edited message, keeping its id. Its keyboard becomes the one in the params, if any,
    /// since Telegram drops the buttons an edit doesn't resend.
    fn edit(&self, bot: &str, message_id: i32, params: &Value) -> Message {
        let mut messages = self.messages.lock().unwrap();
        let chat_id = chat_id(params);
        let text = params["text"].as_str().map(str::to_owned);
        let found = messages
            .iter_mut()
            .find(|message| message.bot == bot && message.chat_id == chat_id && message.message_id == message_id);

        let text = match found {
            Some(message) => {
                message.buttons = buttons(params);
                if text.is_some() {
                    message.text = text;
                }

                message.text.clone()
            }
            None => {
                messages.push(SentMessage {
                    bot: bot.to_owned(),
                    chat_id,
                    topic_id: topic_id(params),
                    message_id,
                    text: text.clone(),
                    buttons: buttons(params),
                });

                text
            }
        };

        message(params, message_id, text)
    }

    /// Forgets the messages a `deleteMessage` or `deleteMessages` call removed.
    fn forget(&self, bot: &str, params: &Value) {
        let chat_id = chat_id(params);
        let deleted: Vec<_> = params["message_id"]
            .as_i64()
            .into_iter()
            .chain(items(params, "message_ids").filter_map(Value::as_i64))
            .collect();

        self.messages.lock().unwrap().retain(|message| {
            !(message.bot == bot && message.chat_id == chat_id && deleted.contains(&message.message_id.into()))
        });
    }

    /// The message a press of `data` lands on, latest first: one with a button carrying exactly
    /// `data` in the forum topic, then one anywhere in the chat, then the latest message in the
    /// topic, then the latest in the chat.
    pub(crate) fn tap_target(&self, bot: &str, chat_id: i64, topic_id: Option<i32>, data: &str) -> Option<Tapped> {
        let messages = self.messages.lock().unwrap();
        let in_chat = || {
            messages
                .iter()
                .rev()
                .filter(|message| message.bot == bot && message.chat_id == chat_id)
        };
        let has_button = |message: &&SentMessage| message.buttons.iter().any(|button| button == data);
        let in_topic = |message: &&SentMessage| message.topic_id == topic_id;

        in_chat()
            .filter(in_topic)
            .find(has_button)
            .or_else(|| in_chat().find(has_button))
            .or_else(|| in_chat().find(in_topic))
            .or_else(|| in_chat().next())
            .map(|message| Tapped {
                message_id: message.message_id,
                text: message.text.clone(),
            })
    }

    /// The ids of the messages this bot has in the chat, latest first.
    pub(crate) fn message_ids(&self, bot: &str, chat_id: i64) -> Vec<i32> {
        let messages = self.messages.lock().unwrap();

        messages
            .iter()
            .rev()
            .filter(|message| message.bot == bot && message.chat_id == chat_id)
            .map(|message| message.message_id)
            .collect()
    }
}

fn is_edit(method: &str) -> bool {
    method.starts_with("edit") || method == "stopMessageLiveLocation"
}

fn chat_id(params: &Value) -> i64 {
    params["chat_id"].as_i64().unwrap_or(0)
}

fn topic_id(params: &Value) -> Option<i32> {
    params["message_thread_id"]
        .as_i64()
        .and_then(|id| i32::try_from(id).ok())
}

/// The callback data of every button in the params' inline keyboard.
fn buttons(params: &Value) -> Vec<String> {
    items(&params["reply_markup"], "inline_keyboard")
        .flat_map(|row| row.as_array().into_iter().flatten())
        .filter_map(|button| button["callback_data"].as_str().map(str::to_owned))
        .collect()
}

fn message(params: &Value, message_id: i32, text: Option<String>) -> Message {
    let chat = Chat::builder()
        .id(chat_id(params))
        .type_field(ChatType::Private)
        .build();
    let date = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());

    Message::builder()
        .message_id(message_id)
        .date(date)
        .chat(chat)
        .maybe_text(text)
        .build()
}

fn items<'a>(params: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    params[key].as_array().into_iter().flatten()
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

const FILE_PATH_PREFIX: &str = "files/";

fn refusal(code: u64, description: &str) -> frankenstein::Error {
    frankenstein::Error::Api(ErrorResponse {
        ok: false,
        description: description.to_owned(),
        error_code: code,
        parameters: None,
    })
}

struct FakeTransport {
    state: Arc<FakeState>,
}

#[async_trait]
impl Transport for FakeTransport {
    async fn download(&self, _bot: &str, file_path: &str) -> Result<Vec<u8>, frankenstein::Error> {
        self.state.file_bytes(file_path)
    }

    async fn call(&self, bot: &str, call: Call) -> Result<Value, frankenstein::Error> {
        if !call.internal {
            self.state.record(bot, &call);
        }

        let result = self.state.result(bot, &call)?;

        // Like Telegram, an empty getUpdates waits out its long-poll timeout, so pollers can't spin.
        if call.method == "getUpdates"
            && result.as_array().is_some_and(Vec::is_empty)
            && let Some(timeout) = call.params["timeout"].as_u64().filter(|timeout| *timeout > 0)
        {
            tokio::time::sleep(Duration::from_secs(timeout)).await;
        }

        Ok(json!({ "ok": true, "result": result }))
    }
}

/// The paced fake's waits: recorded, and spent by moving the test application's clock, which the
/// rate limiter reads, instead of sleeping.
struct Travel {
    app: laravel::Application,
    state: Arc<FakeState>,
}

#[async_trait]
impl Waiter for Travel {
    async fn wait(&self, duration: Duration) {
        self.state.record_wait(duration);
        self.app.travel(duration);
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

        Self::faked(Arc::new(FakeState::default()), None)
    }

    /// This fake, with each bot's calls paced to Telegram's flood limits and Telegram's 429s
    /// retried, as in production: `app.swap(Telegram::fake().paced(&app))`.
    ///
    /// It freezes `app`'s clock, which the rate limiter reads, so a test's calls all happen at the
    /// same instant however long they take to run. Waits don't sleep. They move the clock forward
    /// instead, and are recorded for [`waits`](Telegram::waits) and
    /// [`assert_waited`](Telegram::assert_waited). Bots with `TELEGRAM_PACING=false` stay unpaced.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    #[must_use]
    pub fn paced(self, app: &laravel::Application) -> Telegram {
        let Some(state) = self.fake else {
            panic!("Telegram::paced() needs the fake. Swap it in with: app.swap(Telegram::fake().paced(&app));");
        };
        app.freeze_time();
        let waiter = Arc::new(Travel {
            app: app.clone(),
            state: Arc::clone(&state),
        });

        Self::faked(state, Some(waiter))
    }

    fn faked(state: Arc<FakeState>, waiter: Option<Arc<dyn Waiter>>) -> Telegram {
        let config = laravel::config();

        Telegram::assemble(config.section::<TelegramConfig>(), Some(Arc::clone(&state)), |bot| {
            let fake: Arc<dyn Transport> = Arc::new(FakeTransport {
                state: Arc::clone(&state),
            });
            let (transport, paced) = match &waiter {
                Some(waiter) => pacing::layer(fake, bot, Arc::clone(waiter)),
                None => (fake, false),
            };

            Client::new(
                &bot.name,
                transport,
                bot.username().map(str::to_owned),
                Some(Arc::clone(&state)),
                paced,
            )
        })
    }

    /// Sets the `result` the fake returns for `method`, replacing any failure set with [`fail`](Telegram::fail).
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn respond(&self, method: &str, result: Value) {
        let state = require_fake(&self.fake, "Telegram::respond() needs");

        state.failures.lock().unwrap().retain(|(_, failed), _| failed != method);
        state.responses.lock().unwrap().insert(method.to_owned(), result);
    }

    /// Registers a file for `getFile` and downloads: `file_id` now resolves to `bytes`. Other ids
    /// fail as Telegram's unknown ones do.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn file(&self, file_id: &str, bytes: impl Into<Vec<u8>>) {
        let state = require_fake(&self.fake, "Telegram::file() needs");

        state.files.lock().unwrap().insert(file_id.to_owned(), bytes.into());
    }

    /// Makes every bot's calls to `method` fail as Telegram would, with `code` and `description`,
    /// such as `telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user")`.
    ///
    /// The calls are still recorded. The failure lasts for the rest of the test, or until
    /// [`respond`](Telegram::respond) sets a result for `method`.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn fail(&self, method: &str, code: u16, description: &str) {
        require_fake(&self.fake, "Telegram::fail() needs").fail_with(None, method, code, description);
    }

    /// Makes every bot's next `times` calls to `method` fail with Telegram's flood error: a 429 whose
    /// `parameters.retry_after` is `retry_after` seconds. Later calls go through.
    ///
    /// The [paced](Telegram::paced) fake retries them as production does.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn fail_with_retry_after(&self, method: &str, retry_after: u32, times: usize) {
        require_fake(&self.fake, "Telegram::fail_with_retry_after() needs").fail_with_retry_after(
            None,
            method,
            retry_after,
            times,
        );
    }

    /// The waits of the [paced](Telegram::paced) fake, in order: for pacing and for 429 retries.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn waits(&self) -> Vec<Duration> {
        require_fake(&self.fake, "Telegram assertions need").waits()
    }

    /// Asserts that the [paced](Telegram::paced) fake waited at least `at_least` once.
    ///
    /// # Panics
    ///
    /// Panics when no wait was that long, listing the waits. Also panics when this isn't the fake.
    pub fn assert_waited(&self, at_least: Duration) {
        require_fake(&self.fake, "Telegram assertions need").assert_waited(at_least);
    }

    /// The requests sent to `method` through any bot.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn sent(&self, method: &str) -> Vec<SentCall> {
        require_fake(&self.fake, "Telegram assertions need").calls(None, method)
    }

    /// Asserts that some bot sent `method` with params the check accepts.
    ///
    /// The check receives the request's params, e.g. `|p| p["chat_id"] == 42 && p["text"] == "Hi"`.
    ///
    /// # Panics
    ///
    /// Panics when no such request was sent, listing every call made. Also panics when this isn't the fake.
    pub fn assert_sent(&self, method: &str, matches: impl Fn(&Value) -> bool) {
        require_fake(&self.fake, "Telegram assertions need").assert_sent(None, method, matches);
    }

    /// Asserts that bots sent `method` exactly `times` times.
    ///
    /// # Panics
    ///
    /// Panics when the count differs. Also panics when this isn't the fake.
    pub fn assert_sent_times(&self, method: &str, times: usize) {
        require_fake(&self.fake, "Telegram assertions need").assert_sent_times(None, method, times);
    }

    /// Asserts that no bot sent `method`.
    ///
    /// # Panics
    ///
    /// Panics when it was sent. Also panics when this isn't the fake.
    pub fn assert_not_sent(&self, method: &str) {
        require_fake(&self.fake, "Telegram assertions need").assert_not_sent(None, method);
    }

    /// Asserts that bots sent `methods` in this order, though other calls may come between them,
    /// such as `telegram.assert_sent_in_order(&["deleteWebhook", "getUpdates"])`.
    ///
    /// # Panics
    ///
    /// Panics when one of them wasn't sent after the one before it, listing every call made. Also
    /// panics when this isn't the fake.
    pub fn assert_sent_in_order(&self, methods: &[&str]) {
        require_fake(&self.fake, "Telegram assertions need").assert_sent_in_order(None, methods);
    }

    /// Asserts that no bot sent anything.
    ///
    /// # Panics
    ///
    /// Panics when a request was sent. Also panics when this isn't the fake.
    pub fn assert_nothing_sent(&self) {
        require_fake(&self.fake, "Telegram assertions need").assert_nothing_sent(None);
    }

    /// Asserts that some bot approved a pre-checkout query: `answerPreCheckoutQuery` with `ok`.
    ///
    /// # Panics
    ///
    /// Panics when none was approved, listing every call made. Also panics when this isn't the fake.
    pub fn assert_approved(&self) {
        require_fake(&self.fake, "Telegram assertions need").assert_approved(None);
    }

    /// Asserts that some bot declined a pre-checkout query with `reason`, the `error_message` the
    /// person sees.
    ///
    /// # Panics
    ///
    /// Panics when none was declined with that reason, listing every call made. Also panics when
    /// this isn't the fake.
    pub fn assert_declined(&self, reason: &str) {
        require_fake(&self.fake, "Telegram assertions need").assert_declined(None, reason);
    }

    /// Asserts that some bot answered an inline query with params `matches` accepts: the
    /// `answerInlineQuery` params, such as `inline_query_id`, `results` and `next_offset`.
    ///
    /// # Panics
    ///
    /// Panics when no answer matches, listing every call made. Also panics when this isn't the fake.
    pub fn assert_answered_inline(&self, matches: impl Fn(&Value) -> bool) {
        require_fake(&self.fake, "Telegram assertions need").assert_answered_inline(None, matches);
    }

    /// Asserts that no bot answered an inline query.
    ///
    /// # Panics
    ///
    /// Panics when one was answered, listing every call made. Also panics when this isn't the fake.
    pub fn assert_not_answered_inline(&self) {
        require_fake(&self.fake, "Telegram assertions need").assert_not_answered_inline(None);
    }
}

impl Client {
    /// Makes this bot's calls to `method` fail as Telegram would, with `code` and `description`.
    ///
    /// The calls are still recorded. The failure lasts for the rest of the test, or until
    /// [`Telegram::respond`] sets a result for `method`.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn fail(&self, method: &str, code: u16, description: &str) {
        self.fake_state()
            .fail_with(Some(self.bot_name()), method, code, description);
    }

    /// Makes this bot's next `times` calls to `method` fail with Telegram's flood error: a 429 whose
    /// `parameters.retry_after` is `retry_after` seconds. Later calls go through.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn fail_with_retry_after(&self, method: &str, retry_after: u32, times: usize) {
        self.fake_state()
            .fail_with_retry_after(Some(self.bot_name()), method, retry_after, times);
    }

    /// The requests sent to `method` through this bot.
    ///
    /// # Panics
    ///
    /// Panics when this isn't the fake.
    pub fn sent(&self, method: &str) -> Vec<SentCall> {
        self.fake_state().calls(Some(self.bot_name()), method)
    }

    /// Asserts that this bot sent `method` with params the check accepts.
    ///
    /// # Panics
    ///
    /// Panics when it didn't, listing this bot's calls. Also panics when this isn't the fake.
    pub fn assert_sent(&self, method: &str, matches: impl Fn(&Value) -> bool) {
        self.fake_state().assert_sent(Some(self.bot_name()), method, matches);
    }

    /// Asserts that this bot sent `method` exactly `times` times.
    ///
    /// # Panics
    ///
    /// Panics when the count differs. Also panics when this isn't the fake.
    pub fn assert_sent_times(&self, method: &str, times: usize) {
        self.fake_state()
            .assert_sent_times(Some(self.bot_name()), method, times);
    }

    /// Asserts that this bot didn't send `method`.
    ///
    /// # Panics
    ///
    /// Panics when it did. Also panics when this isn't the fake.
    pub fn assert_not_sent(&self, method: &str) {
        self.fake_state().assert_not_sent(Some(self.bot_name()), method);
    }

    /// Asserts that this bot sent `methods` in this order, though other calls may come between them.
    ///
    /// # Panics
    ///
    /// Panics when one of them wasn't sent after the one before it, listing this bot's calls. Also
    /// panics when this isn't the fake.
    pub fn assert_sent_in_order(&self, methods: &[&str]) {
        self.fake_state().assert_sent_in_order(Some(self.bot_name()), methods);
    }

    /// Asserts that this bot sent nothing.
    ///
    /// # Panics
    ///
    /// Panics when it sent a request. Also panics when this isn't the fake.
    pub fn assert_nothing_sent(&self) {
        self.fake_state().assert_nothing_sent(Some(self.bot_name()));
    }

    /// Asserts that this bot approved a pre-checkout query.
    ///
    /// # Panics
    ///
    /// Panics when it didn't, listing this bot's calls. Also panics when this isn't the fake.
    pub fn assert_approved(&self) {
        self.fake_state().assert_approved(Some(self.bot_name()));
    }

    /// Asserts that this bot declined a pre-checkout query with `reason`.
    ///
    /// # Panics
    ///
    /// Panics when it didn't, listing this bot's calls. Also panics when this isn't the fake.
    pub fn assert_declined(&self, reason: &str) {
        self.fake_state().assert_declined(Some(self.bot_name()), reason);
    }

    /// Asserts that this bot answered an inline query with params `matches` accepts.
    ///
    /// # Panics
    ///
    /// Panics when it didn't, listing this bot's calls. Also panics when this isn't the fake.
    pub fn assert_answered_inline(&self, matches: impl Fn(&Value) -> bool) {
        self.fake_state().assert_answered_inline(Some(self.bot_name()), matches);
    }

    /// Asserts that this bot answered no inline query.
    ///
    /// # Panics
    ///
    /// Panics when it did, listing this bot's calls. Also panics when this isn't the fake.
    pub fn assert_not_answered_inline(&self) {
        self.fake_state().assert_not_answered_inline(Some(self.bot_name()));
    }

    fn fake_state(&self) -> &FakeState {
        if let Some(description) = &self.unregistered {
            panic!("{description}");
        }

        require_fake(&self.fake, "Telegram assertions need")
    }
}

fn require_fake<'a>(fake: &'a Option<Arc<FakeState>>, subject: &str) -> &'a FakeState {
    fake.as_deref()
        .unwrap_or_else(|| panic!("{subject} the fake. Swap it in first: let telegram = app.swap(Telegram::fake());"))
}
