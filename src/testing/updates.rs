use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};

use frankenstein::updates::Update;

use crate::config::TelegramConfig;
use crate::conversation::store::{self, ConversationKey};
use crate::menu::store::{self as menu_store, MenuKey};
use crate::payments::{Payload, encode_payload};
use crate::testing::fake::{FakeState, Tapped};
use crate::{CallbackData, Conversation, Membership, Menu, Telegram, callback_data};

const SECRET_HEADER: &str = "x-telegram-bot-api-secret-token";
const ERROR_HEADER: &str = "x-telegram-laravel-error";
const ALLOW_ERRORS_HEADER: &str = "x-telegram-laravel-allow-errors";

/// A fixed, non-zero date: Telegram treats a message dated `0` as inaccessible.
const DATE: u64 = 1_700_000_000;
const BOT_USER_ID: u64 = 999;

/// The group a membership change happens in, unless the test picks a chat.
const MEMBERSHIP_GROUP_ID: i64 = -1_001_000_000_001;

/// Where automatic update ids start, far above the small ids tests pick with `update_id`.
const FIRST_AUTOMATIC_UPDATE_ID: u64 = 1_000_000_000;

static NEXT_UPDATE_ID: AtomicU64 = AtomicU64::new(FIRST_AUTOMATIC_UPDATE_ID);

/// Simulates Telegram updates in feature tests.
pub trait TelegramTestExt {
    /// Starts a fake update for the `default` bot, from user `1001` named "Test" in their private chat.
    ///
    /// Finish it with [`text`](UpdateBuilder::text), [`callback`](UpdateBuilder::callback),
    /// [`tap`](UpdateBuilder::tap), [`pre_checkout`](UpdateBuilder::pre_checkout),
    /// [`successful_payment`](UpdateBuilder::successful_payment),
    /// [`refunded_payment`](UpdateBuilder::refunded_payment), [`membership`](UpdateBuilder::membership),
    /// [`inline_query`](UpdateBuilder::inline_query), [`chosen_inline_result`](UpdateBuilder::chosen_inline_result) or [`update`](UpdateBuilder::update),
    /// then `.await` it.
    fn telegram(&self) -> UpdateBuilder<'_>;
}

impl TelegramTestExt for Application {
    fn telegram(&self) -> UpdateBuilder<'_> {
        UpdateBuilder {
            app: self,
            bot: "default".to_owned(),
            from: 1001,
            chat: None,
            topic: None,
            allow_errors: false,
            kind: None,
            update_id: None,
            offset: None,
        }
    }
}

enum Kind {
    Text(String),
    Callback(String),
    Tap(String),
    PreCheckout { payload: String, stars: u32 },
    Paid { payload: String, stars: u32 },
    Refunded { payload: String, stars: u32 },
    Membership(Membership),
    InlineQuery(String),
    ChosenInlineResult { id: String, query: String },
    Raw(Value),
}

impl Kind {
    fn is_payment(&self) -> bool {
        matches!(self, Self::Paid { .. } | Self::Refunded { .. })
    }

    /// The chat the update happens in when the test picks none: the sender's own, except a group
    /// for the bot's changes in one.
    fn default_chat(&self) -> Option<i64> {
        match self {
            Self::Membership(Membership::Added | Membership::Removed | Membership::Changed) => {
                Some(MEMBERSHIP_GROUP_ID)
            }
            _ => None,
        }
    }
}

/// A fake update posted to a bot's webhook when awaited.
///
/// Awaiting returns the webhook's [`TestResponse`]. If the handler failed, it panics with the
/// error and the update, unless [`allow_errors`](Self::allow_errors) was called.
#[must_use = "an UpdateBuilder does nothing until it is awaited"]
pub struct UpdateBuilder<'a> {
    app: &'a Application,
    bot: String,
    from: u64,
    chat: Option<i64>,
    topic: Option<i32>,
    allow_errors: bool,
    kind: Option<Kind>,
    update_id: Option<i64>,
    offset: Option<String>,
}

impl UpdateBuilder<'_> {
    /// Sends the update to this bot instead of `default`.
    pub fn bot(mut self, name: &str) -> Self {
        self.bot = name.to_owned();
        self
    }

    /// Sends a text message. A text starting with `/` carries a `bot_command` entity.
    pub fn text(mut self, text: &str) -> Self {
        self.kind = Some(Kind::Text(text.to_owned()));
        self
    }

    /// Sends a button press with this callback data, on a message from the bot.
    pub fn callback(mut self, data: &str) -> Self {
        self.kind = Some(Kind::Callback(data.to_owned()));
        self
    }

    /// Presses the button carrying `value`, as [`Button::data`](crate::Button::data) writes it.
    ///
    /// The press lands on the latest message the fake sent in this chat with a button carrying
    /// exactly that data, preferring one in this builder's forum topic; else the latest message
    /// sent in the topic, else in the chat, else message `1`.
    ///
    /// # Panics
    ///
    /// Panics when `value` can't be encoded, with the reason.
    pub fn tap(mut self, value: impl CallbackData) -> Self {
        let data = callback_data::encode(&value).unwrap_or_else(|error| panic!("Can't tap the button: {error}"));

        self.kind = Some(Kind::Tap(data));
        self
    }

    /// Sends a pre-checkout query for an invoice of `stars` Telegram Stars carrying `payload`.
    ///
    /// # Panics
    ///
    /// Panics when `payload` can't be encoded, with the reason.
    pub fn pre_checkout(mut self, payload: impl Payload, stars: u32) -> Self {
        self.kind = Some(Kind::PreCheckout {
            payload: encoded(&payload),
            stars,
        });
        self
    }

    /// Sends a message with a `successful_payment` of `stars` Telegram Stars carrying `payload`.
    /// Its `telegram_payment_charge_id` is `charge-<update_id>`.
    ///
    /// # Panics
    ///
    /// Panics when `payload` can't be encoded, with the reason.
    pub fn successful_payment(mut self, payload: impl Payload, stars: u32) -> Self {
        self.kind = Some(Kind::Paid {
            payload: encoded(&payload),
            stars,
        });
        self
    }

    /// Sends a message with a `refunded_payment` of `stars` Telegram Stars carrying `payload`.
    /// Its `telegram_payment_charge_id` is `charge-<update_id>`.
    ///
    /// # Panics
    ///
    /// Panics when `payload` can't be encoded, with the reason.
    pub fn refunded_payment(mut self, payload: impl Payload, stars: u32) -> Self {
        self.kind = Some(Kind::Refunded {
            payload: encoded(&payload),
            stars,
        });
        self
    }

    /// Sends a `my_chat_member` update for `change` to the bot, from the sender.
    ///
    /// `Blocked` and `Unblocked` are for private chats: combined with [`chat`](Self::chat) set to a
    /// group, or with [`topic`](Self::topic), the update maps to the group cases (`Blocked` to
    /// `Removed`, say). `Blocked` and `Unblocked` happen in the sender's private chat; `Added`, `Removed` and
    /// `Changed` in a group, as the group's `-1001000000001` unless [`chat`](Self::chat) picks one.
    pub fn membership(mut self, change: Membership) -> Self {
        self.kind = Some(Kind::Membership(change));
        self
    }

    /// Sends an inline query with this text, as if the sender typed `@yourbot <query>`.
    /// Pair it with [`offset`](Self::offset) to ask for a later page.
    pub fn inline_query(mut self, query: &str) -> Self {
        self.kind = Some(Kind::InlineQuery(query.to_owned()));
        self
    }

    /// Sets the offset of an [`inline_query`](Self::inline_query), as Telegram sends it when the
    /// person scrolls to the end of the results. The default is empty, the first page.
    pub fn offset(mut self, offset: &str) -> Self {
        self.offset = Some(offset.to_owned());
        self
    }

    /// Sends a chosen inline result update: the sender picked the result `result_id`, while the
    /// inline query was `query`.
    pub fn chosen_inline_result(mut self, result_id: &str, query: &str) -> Self {
        self.kind = Some(Kind::ChosenInlineResult {
            id: result_id.to_owned(),
            query: query.to_owned(),
        });
        self
    }

    /// Sends this update as is. An `update_id` is added when it has none.
    pub fn update(mut self, update: Value) -> Self {
        self.kind = Some(Kind::Raw(update));
        self
    }

    /// Sets the sender's user id. The default is `1001`.
    pub fn from(mut self, user_id: u64) -> Self {
        self.from = user_id;
        self
    }

    /// Sets the chat id. The default is the sender's private chat; a negative id is a group the sender writes in.
    pub fn chat(mut self, chat_id: i64) -> Self {
        self.chat = Some(chat_id);
        self
    }

    /// Sends the message in this forum topic of the chat, which becomes a forum supergroup.
    pub fn topic(mut self, topic_id: i32) -> Self {
        self.topic = Some(topic_id);
        self
    }

    /// The saved `C` conversation of this builder's bot, sender, chat and forum topic, if one is active.
    ///
    /// # Panics
    ///
    /// Panics when another conversation is saved for them, or the saved state no longer fits `C`.
    pub async fn conversation<C: Conversation>(self) -> Option<C> {
        let key = ConversationKey::new(
            &self.bot,
            self.chat.unwrap_or(self.from as i64),
            self.topic.unwrap_or(0),
            self.from,
        );
        let saved = store::load(&key).await.expect("the saved conversation should load")?;

        assert!(
            saved.name == C::NAME,
            "Expected the `{}` conversation, but `{}` is active.",
            C::NAME,
            saved.name,
        );

        Some(serde_json::from_value(saved.state).unwrap_or_else(|error| {
            panic!(
                "The saved `{}` conversation doesn't match its fields: {error}.",
                C::NAME
            )
        }))
    }

    /// The state of the latest `M` menu the fake sent in this builder's bot and chat that is still open.
    ///
    /// # Panics
    ///
    /// Panics without the fake, or when the saved state no longer fits `M`.
    pub async fn menu<M: Menu>(self) -> Option<M> {
        let telegram = self.app.resolve::<Telegram>().await;
        let Some(fake) = &telegram.fake else {
            panic!(
                "app.telegram().menu() needs the fake. Swap it in first: let telegram = app.swap(Telegram::fake());"
            );
        };
        let chat_id = self.chat.unwrap_or(self.from as i64);

        for message_id in fake.message_ids(&self.bot, chat_id) {
            let key = MenuKey::new(&self.bot, chat_id, message_id);
            let saved = menu_store::load(&key).await.expect("the saved menu should load");

            if let Some(saved) = saved.filter(|saved| saved.name == M::NAME) {
                return Some(serde_json::from_value(saved.state).unwrap_or_else(|error| {
                    panic!("The saved `{}` menu doesn't match its fields: {error}.", M::NAME)
                }));
            }
        }

        None
    }

    /// Sends the update with this `update_id`, such as the same id twice to see a redelivered
    /// update handled once.
    ///
    /// Automatic ids start at 1,000,000,000, so any id below that never collides with an update
    /// sent without one.
    pub fn update_id(mut self, id: i64) -> Self {
        self.update_id = Some(id);
        self
    }

    /// Returns the response even when the handler failed, as it would in production.
    pub fn allow_errors(mut self) -> Self {
        self.allow_errors = true;
        self
    }
}

fn encoded(payload: &impl Payload) -> String {
    encode_payload(payload).unwrap_or_else(|error| panic!("Can't build the payment update: {error}"))
}

/// The update JSON for `kind`. A button press lands on `tapped`, or message `1` with no text.
fn build(kind: &Kind, from: u64, chat: Option<i64>, topic: Option<i32>, tapped: Option<&Tapped>) -> Value {
    let user = json!({"id": from, "is_bot": false, "first_name": "Test"});
    let chat_id = chat.or(kind.default_chat()).unwrap_or(from as i64);
    let chat = if topic.is_some() {
        json!({"id": chat_id, "type": "supergroup", "title": "Test forum", "is_forum": true})
    } else if chat_id < 0 {
        json!({"id": chat_id, "type": "group", "title": "Test group"})
    } else {
        json!({"id": chat_id, "type": "private", "first_name": "Test"})
    };

    let mut update = match kind {
        Kind::Text(text) => json!({"message": {
            "message_id": 1, "date": DATE, "chat": chat, "from": user, "text": text,
        }}),
        Kind::Callback(data) | Kind::Tap(data) => json!({"callback_query": {
            "id": "1",
            "from": user,
            "chat_instance": "1",
            "data": data,
            "message": {
                "message_id": tapped.map_or(1, |tapped| tapped.message_id),
                "date": DATE,
                "chat": chat,
                "text": tapped.and_then(|tapped| tapped.text.as_deref()).unwrap_or_default(),
                "from": {"id": BOT_USER_ID, "is_bot": true, "first_name": "Bot"},
            },
        }}),
        Kind::PreCheckout { payload, stars } => json!({"pre_checkout_query": {
            "id": "1", "from": user, "currency": "XTR", "total_amount": stars, "invoice_payload": payload,
        }}),
        Kind::Paid { payload, stars } => json!({"message": {
            "message_id": 1, "date": DATE, "chat": chat, "from": user,
            "successful_payment": {
                "currency": "XTR", "total_amount": stars, "invoice_payload": payload,
                "telegram_payment_charge_id": "", "provider_payment_charge_id": "",
            },
        }}),
        Kind::Refunded { payload, stars } => json!({"message": {
            "message_id": 1, "date": DATE, "chat": chat, "from": user,
            "refunded_payment": {
                "currency": "XTR", "total_amount": stars, "invoice_payload": payload,
                "telegram_payment_charge_id": "",
            },
        }}),
        Kind::Membership(change) => {
            let (old, new) = membership_statuses(*change);
            let bot = json!({"id": BOT_USER_ID, "is_bot": true, "first_name": "Bot"});

            json!({"my_chat_member": {
                "chat": chat, "from": user, "date": DATE,
                "old_chat_member": member_of(old, &bot),
                "new_chat_member": member_of(new, &bot),
            }})
        }
        Kind::InlineQuery(query) => json!({"inline_query": {
            "id": "1", "from": user, "query": query, "offset": "",
        }}),
        Kind::ChosenInlineResult { id, query } => json!({"chosen_inline_result": {
            "result_id": id, "from": user, "query": query,
        }}),
        Kind::Raw(update) => update.clone(),
    };

    if let Kind::Text(text) = kind
        && text.starts_with('/')
    {
        let command = text.split_whitespace().next().unwrap_or(text);

        update["message"]["entities"] =
            json!([{"type": "bot_command", "offset": 0, "length": command.encode_utf16().count()}]);
    }

    let message = match kind {
        Kind::Text(_) | Kind::Paid { .. } | Kind::Refunded { .. } => update.get_mut("message"),
        Kind::Callback(_) | Kind::Tap(_) => update.pointer_mut("/callback_query/message"),
        Kind::PreCheckout { .. }
        | Kind::Membership(_)
        | Kind::InlineQuery(_)
        | Kind::ChosenInlineResult { .. }
        | Kind::Raw(_) => None,
    };

    if let (Some(topic), Some(message)) = (topic, message.and_then(Value::as_object_mut)) {
        message.insert("is_topic_message".to_owned(), true.into());
        message.insert("message_thread_id".to_owned(), topic.into());
    }

    if let Some(object) = update.as_object_mut() {
        object
            .entry("update_id")
            .or_insert_with(|| NEXT_UPDATE_ID.fetch_add(1, Ordering::Relaxed).into());
    }
    if kind.is_payment() {
        name_charge(&mut update);
    }

    update
}

/// The bot's old and new status in the chat for a change.
fn membership_statuses(change: Membership) -> (&'static str, &'static str) {
    match change {
        Membership::Blocked => ("member", "kicked"),
        Membership::Unblocked => ("kicked", "member"),
        Membership::Added => ("left", "member"),
        Membership::Removed => ("member", "left"),
        _ => ("member", "administrator"),
    }
}

/// The bot as a chat member with `status`.
fn member_of(status: &str, bot: &Value) -> Value {
    match status {
        "kicked" => json!({"status": "kicked", "user": bot, "until_date": 0}),
        "administrator" => json!({
            "status": "administrator", "user": bot, "can_be_edited": false, "is_anonymous": false,
            "can_manage_chat": true, "can_delete_messages": true, "can_manage_video_chats": false,
            "can_restrict_members": false, "can_promote_members": false, "can_change_info": false,
            "can_invite_users": true, "can_send_welcome_messages": false,
        }),
        status => json!({"status": status, "user": bot}),
    }
}

/// Names a payment's charge after the update: `charge-<update_id>`.
fn name_charge(update: &mut Value) {
    let charge = format!("charge-{}", update["update_id"]);

    for payment in ["successful_payment", "refunded_payment"] {
        if let Some(payment) = update.pointer_mut(&format!("/message/{payment}"))
            && let Some(payment) = payment.as_object_mut()
        {
            payment.insert("telegram_payment_charge_id".to_owned(), charge.clone().into());
        }
    }
}

impl UpdateBuilder<'_> {
    /// Queues the update for the bot's next `getUpdates` instead of posting it, for testing
    /// `telegram:run`, and returns its `update_id`. Queued and posted updates share one sequence
    /// of ids, so no two are taken for duplicates.
    ///
    /// # Panics
    ///
    /// Panics without the fake or an update, or when the bot isn't registered.
    pub async fn enqueue(self) -> i64 {
        let telegram = self.app.resolve::<Telegram>().await;
        let (fake, update) = self.prepare(&telegram, "enqueueing");
        let id = update["update_id"].as_i64().unwrap_or_default();
        fake.enqueue(&self.bot, update);

        id
    }

    /// The update JSON, after checking there is one, that its bot is registered, that the fake is
    /// in, and that frankenstein can read it.
    fn prepare<'t>(&self, telegram: &'t Telegram, action: &str) -> (&'t FakeState, Value) {
        let Some(kind) = &self.kind else {
            panic!(
                "app.telegram() has no update to send. Call .text(..), .callback(..), .tap(..), .pre_checkout(..), .successful_payment(..), .refunded_payment(..), .membership(..), .inline_query(..), .chosen_inline_result(..) or .update(..) before {action}."
            );
        };
        let config = self.app.config().section::<TelegramConfig>();

        if config.bot(&self.bot).is_none() {
            let registered = config
                .bots
                .iter()
                .map(|bot| bot.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");

            panic!(
                "The Telegram bot `{}` isn't registered. Registered bots: {registered}.",
                self.bot
            );
        }

        // Without the fake, handler errors become silent 200s and requests could reach Telegram.
        let Some(fake) = &telegram.fake else {
            panic!("app.telegram() needs the fake. Swap it in first: let telegram = app.swap(Telegram::fake());");
        };

        let tapped = match kind {
            Kind::Tap(data) => fake.tap_target(&self.bot, self.chat.unwrap_or(self.from as i64), self.topic, data),
            _ => None,
        };
        let mut update = build(kind, self.from, self.chat, self.topic, tapped.as_ref());

        if let (Some(offset), Some(query)) = (&self.offset, update.get_mut("inline_query")) {
            query["offset"] = offset.clone().into();
        }

        if let Some(id) = self.update_id {
            update["update_id"] = id.into();
            if kind.is_payment() {
                name_charge(&mut update);
            }
        }

        if !self.allow_errors
            && let Err(error) = serde_json::from_value::<Update>(update.clone())
        {
            panic!(
                "The simulated update isn't a Telegram update this version of frankenstein understands: {error}\n\nUpdate: {}\n\nCall .allow_errors() to send it anyway.",
                pretty(&update)
            );
        }

        (fake, update)
    }
}

impl<'a> IntoFuture for UpdateBuilder<'a> {
    type Output = TestResponse;
    type IntoFuture = Pin<Box<dyn Future<Output = TestResponse> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        let app = self.app;

        Box::pin(async move {
            let telegram = app.resolve::<Telegram>().await;
            let (_, update) = self.prepare(&telegram, "awaiting");
            let secret = app
                .config()
                .section::<TelegramConfig>()
                .bot(&self.bot)
                .and_then(|bot| bot.webhook_secret())
                .map(str::to_owned);

            let mut request = app.post(format!("/api/telegram/{}/webhook", self.bot));

            if let Some(secret) = &secret {
                request = request.header(SECRET_HEADER, secret);
            }

            if self.allow_errors {
                request = request.header(ALLOW_ERRORS_HEADER, "1");
            }

            let response = request.json(&update).await;

            if !self.allow_errors && response.header(ERROR_HEADER).is_some() {
                panic!(
                    "The Telegram handler failed: {}\n\nUpdate: {}",
                    response.text(),
                    pretty(&update)
                );
            }

            response
        })
    }
}

fn pretty(update: &Value) -> String {
    serde_json::to_string_pretty(update).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use frankenstein::types::MaybeInaccessibleMessage;
    use frankenstein::updates::{Update, UpdateContent};

    use super::*;

    fn parse(kind: Kind) -> (Value, Update) {
        let value = build(&kind, 1001, None, None, None);
        let update = serde_json::from_value(value.clone()).expect("the update should deserialize");

        (value, update)
    }

    #[test]
    fn text_updates_deserialize_with_the_default_sender() {
        let (_, update) = parse(Kind::Text("hello".into()));

        let UpdateContent::Message(message) = update.content else {
            panic!("expected a message");
        };
        let from = message.from.unwrap();
        assert_eq!((from.id, from.first_name.as_str(), from.is_bot), (1001, "Test", false));
        assert_eq!(message.chat.id, 1001);
        assert_eq!(message.text.as_deref(), Some("hello"));
        assert!(message.entities.is_none());
    }

    #[test]
    fn commands_get_a_bot_command_entity_over_the_first_token() {
        let (value, update) = parse(Kind::Text("/start@my_bot  some args".into()));

        let entity = &value["message"]["entities"][0];
        assert_eq!(entity["type"], "bot_command");
        assert_eq!(entity["offset"], 0);
        assert_eq!(entity["length"], 13);
        assert!(matches!(update.content, UpdateContent::Message(_)));
    }

    #[test]
    fn command_length_counts_utf16_units() {
        let (value, _) = parse(Kind::Text("/caf\u{e9}\u{1f600} x".into()));

        assert_eq!(value["message"]["entities"][0]["length"], 7);
    }

    #[test]
    fn callback_updates_deserialize_with_a_bot_message_in_the_chat() {
        let value = build(&Kind::Callback("vote:yes".into()), 5, Some(77), None, None);
        let update: Update = serde_json::from_value(value).expect("the update should deserialize");

        let UpdateContent::CallbackQuery(query) = update.content else {
            panic!("expected a callback query");
        };
        assert_eq!(query.from.id, 5);
        assert_eq!(query.data.as_deref(), Some("vote:yes"));
        let Some(MaybeInaccessibleMessage::Message(message)) = query.message else {
            panic!("expected an accessible message");
        };
        assert_eq!(message.chat.id, 77);
        assert!(message.from.unwrap().is_bot);
    }

    #[test]
    fn negative_chat_ids_build_a_group_with_the_sender() {
        let value = build(&Kind::Text("hi".into()), 5, Some(-100), None, None);
        let update: Update = serde_json::from_value(value.clone()).expect("the update should deserialize");

        assert_eq!(value["message"]["chat"]["type"], "group");
        let UpdateContent::Message(message) = update.content else {
            panic!("expected a message");
        };
        assert_eq!(message.chat.id, -100);
        assert_eq!(message.from.unwrap().id, 5);
    }

    #[test]
    fn topics_mark_the_message_as_a_forum_topic_message() {
        let value = build(&Kind::Text("hi".into()), 5, Some(-100), Some(7), None);
        let update: Update = serde_json::from_value(value).expect("the update should deserialize");

        let UpdateContent::Message(message) = update.content else {
            panic!("expected a message");
        };
        assert_eq!(message.is_topic_message, Some(true));
        assert_eq!(message.message_thread_id, Some(7));
        assert_eq!(message.chat.is_forum, Some(true));
    }

    #[test]
    fn update_ids_increase_and_raw_ids_are_kept() {
        let first = build(&Kind::Raw(json!({"x": 1})), 1, None, None, None);
        let second = build(&Kind::Raw(json!({"x": 1})), 1, None, None, None);

        assert!(second["update_id"].as_u64() > first["update_id"].as_u64());
        assert!(first["update_id"].as_u64() >= Some(FIRST_AUTOMATIC_UPDATE_ID));
        assert_eq!(
            build(&Kind::Raw(json!({"update_id": 99})), 1, None, None, None)["update_id"],
            99
        );
    }
}
