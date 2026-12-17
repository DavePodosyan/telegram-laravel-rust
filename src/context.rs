use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use frankenstein::inline_mode::{ChosenInlineResult, InlineQueryResult};
use frankenstein::payments::SuccessfulPayment;
use frankenstein::types::{ChatId, MaybeInaccessibleMessage, Message, User};
use frankenstein::updates::{Update, UpdateContent};

use crate::callback_data::{self, CallbackData};
use crate::client::Client;
use crate::conversation::{ConversationKey, Intent, store};
use crate::edit::EditBuilder;
use crate::files::FileRef;
use crate::inline::InlineAnswerBuilder;
use crate::media::{Media, MediaBuilder, MediaKind};
use crate::membership;
use crate::payments::routes::invoice_payload;
use crate::payments::{InvoiceBuilder, Payload, decode_payload};
use crate::reply::{AnswerCallbackBuilder, ReplyBuilder};
use crate::webhook::Routers;
use crate::{Conversation, Ended, Flow, Membership, Menu};

type Values = Mutex<HashMap<TypeId, Box<dyn Any + Send + Sync>>>;

/// What this update asked of conversations, applied once the whole update succeeds.
#[derive(Default)]
struct Conversations {
    /// The last start or end recorded, with the conversation whose step was running when it was recorded.
    intent: Option<(Intent, Option<&'static str>)>,
    /// The conversation whose step is handling this update.
    running: Option<&'static str>,
}

/// One incoming update, the bot that received it, and typed values shared between middleware and handlers.
#[derive(Clone)]
pub struct Context(Arc<ContextInner>);

struct ContextInner {
    bot: String,
    client: Client,
    update: Arc<Update>,
    command_args: Option<String>,
    callback_data: Option<String>,
    values: Arc<Values>,
    conversations: Arc<Mutex<Conversations>>,
    /// Whether the update's callback query has been answered.
    answered: Arc<AtomicBool>,
}

impl Context {
    pub(crate) fn new(bot: String, client: Client, update: Update) -> Self {
        Self(Arc::new(ContextInner {
            bot,
            client,
            update: Arc::new(update),
            command_args: None,
            callback_data: None,
            values: Arc::default(),
            conversations: Arc::default(),
            answered: Arc::default(),
        }))
    }

    /// The same update and values, with what the router matched attached.
    pub(crate) fn with_match(&self, command_args: Option<String>, callback_data: Option<String>) -> Self {
        Self(Arc::new(ContextInner {
            bot: self.0.bot.clone(),
            client: self.0.client.clone(),
            update: self.0.update.clone(),
            command_args,
            callback_data,
            values: self.0.values.clone(),
            conversations: self.0.conversations.clone(),
            answered: self.0.answered.clone(),
        }))
    }

    pub fn update(&self) -> &Update {
        self.0.update.as_ref()
    }

    pub fn message(&self) -> Option<&Message> {
        match &self.0.update.content {
            UpdateContent::Message(message) => Some(message),
            _ => None,
        }
    }

    /// The file the message carries, such as its document or photo (the largest size).
    pub fn file(&self) -> Option<FileRef> {
        FileRef::of(self.message()?)
    }

    /// Downloads the file with `file_id`, such as [`ctx.file()`](Self::file)'s `id`, up to the Bot
    /// API's 20 MB limit.
    pub async fn download(&self, file_id: &str) -> laravel::Result<Vec<u8>> {
        self.0.client.download(file_id).await
    }

    /// The message's text, or its caption when it has none.
    pub fn text(&self) -> Option<&str> {
        let message = self.message()?;

        message.text.as_deref().or(message.caption.as_deref())
    }

    pub fn command_args(&self) -> Option<&str> {
        self.0.command_args.as_deref()
    }

    pub fn callback_data(&self) -> Option<&str> {
        self.0.callback_data.as_deref()
    }

    /// Reads the pressed button's data as a `T`, written by [`Button::data`](crate::Button::data).
    ///
    /// Fails with a hint when the update isn't a button press with data, or the data isn't a `T`.
    pub fn data<T: CallbackData>(&self) -> laravel::Result<T> {
        let UpdateContent::CallbackQuery(query) = &self.0.update.content else {
            return Err(self.missing("has no callback data", "ctx.data()"));
        };
        let data = query
            .data
            .as_deref()
            .ok_or_else(|| self.missing("has no callback data", "ctx.data()"))?;

        callback_data::decode(data)
    }

    /// Reads the invoice payload of a pre-checkout query, `successful_payment` or
    /// `refunded_payment` as a `T`, written by [`ctx.invoice`](Self::invoice).
    ///
    /// Fails with a hint when the update carries no invoice payload, or the payload isn't a `T`.
    pub fn payload<T: Payload>(&self) -> laravel::Result<T> {
        let (_, payload) =
            invoice_payload(self).ok_or_else(|| self.missing("has no invoice payload", "ctx.payload()"))?;

        decode_payload(payload)
    }

    /// What a `my_chat_member` update means for the bot, as [`bot.membership`](crate::Bot::membership) routes receive it.
    ///
    /// Fails with a hint when the update isn't a `my_chat_member` update.
    pub(crate) fn membership(&self) -> laravel::Result<Membership> {
        membership::of(self).ok_or_else(|| self.missing("isn't a my_chat_member update", "bot.membership(..)"))
    }

    /// The text of an inline query, what the person typed after `@yourbot`.
    pub fn inline_query(&self) -> Option<&str> {
        match &self.0.update.content {
            UpdateContent::InlineQuery(query) => Some(&query.query),
            _ => None,
        }
    }

    /// The offset of an inline query: empty for the first page, else the `next_offset` an earlier answer set.
    pub fn inline_offset(&self) -> Option<&str> {
        match &self.0.update.content {
            UpdateContent::InlineQuery(query) => Some(&query.offset),
            _ => None,
        }
    }

    /// The result a person picked, in a chosen inline result update.
    pub fn chosen_inline_result(&self) -> Option<&ChosenInlineResult> {
        match &self.0.update.content {
            UpdateContent::ChosenInlineResult(chosen) => Some(chosen),
            _ => None,
        }
    }

    /// Answers the update's inline query with `results`, sent at once when awaited: an answer
    /// is worthless once the person types on.
    ///
    /// Takes an [`InlineResult`](crate::InlineResult) or any frankenstein `InlineQueryResult`.
    pub fn answer_inline(
        &self,
        results: impl IntoIterator<Item = impl Into<InlineQueryResult>>,
    ) -> InlineAnswerBuilder {
        InlineAnswerBuilder::new(self.clone(), results.into_iter().map(Into::into).collect())
    }

    /// The `successful_payment` of a payment message: its `telegram_payment_charge_id`,
    /// `total_amount` and the rest.
    ///
    /// Fails with a hint when the update isn't a message with a successful payment.
    pub fn payment(&self) -> laravel::Result<&SuccessfulPayment> {
        self.message()
            .and_then(|message| message.successful_payment.as_deref())
            .ok_or_else(|| self.missing("has no successful payment", "ctx.payment()"))
    }

    /// The user behind the update: a message's sender, or the user who pressed, queried, paid, joined, voted or reacted.
    pub fn from(&self) -> laravel::Result<&User> {
        let content = &self.0.update.content;

        match content {
            UpdateContent::CallbackQuery(query) => Some(&query.from),
            UpdateContent::InlineQuery(query) => Some(&query.from),
            UpdateContent::ChosenInlineResult(result) => Some(&result.from),
            UpdateContent::WidgetQuery(query) => Some(&query.from),
            UpdateContent::SharedWidgetQuery(query) => Some(&query.from),
            UpdateContent::ShippingQuery(query) => Some(&query.from),
            UpdateContent::PreCheckoutQuery(query) => Some(&query.from),
            UpdateContent::PurchasedPaidMedia(purchase) => Some(&purchase.from),
            UpdateContent::MyChatMember(member) | UpdateContent::ChatMember(member) => Some(&member.from),
            UpdateContent::ChatJoinRequest(request) => Some(&request.from),
            UpdateContent::PollAnswer(answer) => answer.user.as_deref(),
            UpdateContent::MessageReaction(reaction) => reaction.user.as_ref(),
            UpdateContent::BusinessConnection(connection) => Some(&connection.user),
            UpdateContent::ManagedBot(managed) => Some(&managed.user),
            UpdateContent::Subscription(subscription) => Some(&subscription.user),
            content => incoming_message(content).and_then(|message| message.from.as_deref()),
        }
        .ok_or_else(|| self.missing("has no sender", "ctx.from()"))
    }

    /// The chat the update happened in, such as a message's chat or the chat of a callback query's message.
    pub fn chat_id(&self) -> laravel::Result<i64> {
        let content = &self.0.update.content;

        match content {
            UpdateContent::CallbackQuery(query) => query.message.as_ref().map(|message| match message {
                MaybeInaccessibleMessage::Message(message) => message.chat.id,
                MaybeInaccessibleMessage::InaccessibleMessage(message) => message.chat.id,
            }),
            UpdateContent::WidgetQuery(query) => query.chat.as_ref().map(|chat| chat.id),
            UpdateContent::MyChatMember(member) | UpdateContent::ChatMember(member) => Some(member.chat.id),
            UpdateContent::ChatJoinRequest(request) => Some(request.chat.id),
            UpdateContent::MessageReaction(reaction) => Some(reaction.chat.id),
            UpdateContent::MessageReactionCount(count) => Some(count.chat.id),
            UpdateContent::ChatBoost(boost) => Some(boost.chat.id),
            UpdateContent::RemovedChatBoost(boost) => Some(boost.chat.id),
            UpdateContent::DeletedBusinessMessages(deleted) => Some(deleted.chat.id),
            UpdateContent::StoppedMessageGeneration(stopped) => Some(stopped.chat.id),
            content => incoming_message(content).map(|message| message.chat.id),
        }
        .ok_or_else(|| self.missing("has no chat", "ctx.chat_id()"))
    }

    /// The topic to reply in: the forum topic of the update's message, if it was sent in one.
    pub(crate) fn topic_id(&self) -> Option<i32> {
        let content = &self.0.update.content;
        let message = match content {
            UpdateContent::CallbackQuery(query) => match &query.message {
                Some(MaybeInaccessibleMessage::Message(message)) => Some(message.as_ref()),
                _ => None,
            },
            content => incoming_message(content),
        }?;

        message
            .is_topic_message
            .unwrap_or(false)
            .then_some(message.message_thread_id)
            .flatten()
    }

    /// The name of the bot that received this update.
    pub fn bot_name(&self) -> &str {
        &self.0.bot
    }

    /// The Bot API client for the bot that received this update.
    pub fn api(&self) -> &Client {
        &self.0.client
    }

    /// Stores a value for later middleware and handlers, replacing any earlier value of the same type.
    pub fn set<T: Clone + Send + Sync + 'static>(&self, value: T) {
        self.0.values.lock().unwrap().insert(TypeId::of::<T>(), Box::new(value));
    }

    pub fn get<T: Clone + Send + Sync + 'static>(&self) -> laravel::Result<T> {
        let values = self.0.values.lock().unwrap();

        values
            .get(&TypeId::of::<T>())
            .and_then(|value| value.downcast_ref::<T>())
            .cloned()
            .ok_or_else(|| {
                laravel::abort_with(
                    500,
                    format!(
                        "No `{}` was set on this Telegram context. Set it in a middleware with ctx.set(value).",
                        type_name::<T>(),
                    ),
                )
            })
    }

    /// Replies in the update's chat.
    pub fn reply(&self, text: impl Into<String>) -> ReplyBuilder {
        ReplyBuilder::new(self.clone(), text.into())
    }

    /// Replies with a photo in the update's chat, in its forum topic if it has one.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn reply_photo(&self, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            MediaKind::Photo,
            file.into(),
        )
    }

    /// Replies with a document in the update's chat, in its forum topic if it has one.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn reply_document(&self, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            MediaKind::Document,
            file.into(),
        )
    }

    /// Replies with a video in the update's chat, in its forum topic if it has one.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn reply_video(&self, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            MediaKind::Video,
            file.into(),
        )
    }

    /// Replies with an audio file in the update's chat, in its forum topic if it has one.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn reply_audio(&self, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            MediaKind::Audio,
            file.into(),
        )
    }

    /// Replies with a voice note in the update's chat, in its forum topic if it has one.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn reply_voice(&self, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            MediaKind::Voice,
            file.into(),
        )
    }

    /// Replies with an animation in the update's chat, in its forum topic if it has one.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn reply_animation(&self, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            MediaKind::Animation,
            file.into(),
        )
    }

    /// Sends an invoice for `stars` Telegram Stars to the update's chat, in its forum topic if it has one.
    ///
    /// The `payload` comes back, decoded, with the pre-checkout query and the payment.
    pub fn invoice(
        &self,
        title: impl Into<String>,
        description: impl Into<String>,
        payload: &impl Payload,
        stars: u32,
    ) -> InvoiceBuilder {
        InvoiceBuilder::new(
            self.0.client.clone(),
            self.chat_id().map(ChatId::Integer),
            self.topic_id(),
            title.into(),
            description.into(),
            payload,
            stars,
        )
    }

    /// Answers the update's callback query, which stops the button's loading spinner.
    ///
    /// A callback query nothing answered is answered without text once the update has been handled.
    pub fn answer_callback(&self) -> AnswerCallbackBuilder {
        AnswerCallbackBuilder::new(self.clone())
    }

    /// Edits the message whose button was pressed, replacing its text.
    ///
    /// Telegram drops the message's buttons unless the edit sends a keyboard again. Editing to the
    /// same text and buttons succeeds.
    pub fn edit(&self, text: impl Into<String>) -> EditBuilder {
        EditBuilder::new(self.clone(), text.into())
    }

    pub(crate) fn mark_answered(&self) {
        self.0.answered.store(true, Ordering::Relaxed);
    }

    pub(crate) fn answered(&self) -> bool {
        self.0.answered.load(Ordering::Relaxed)
    }

    /// Starts `conversation` for the person behind this update, replacing the conversation they're in.
    ///
    /// Its `start` runs right away. Once the update has been handled without an error, it becomes the
    /// active conversation, unless `start` returned [`Flow::End`] or [`Flow::Pass`]; the conversation it
    /// replaces ends either way. That conversation's `ended` runs then, after the current handler has
    /// returned, so it comes after this conversation's `start`.
    pub async fn start<C: Conversation>(&self, mut conversation: C) -> laravel::Result<()> {
        if ConversationKey::for_update(self).is_none() {
            return Err(laravel::abort_with(
                500,
                format!(
                    "This Telegram update (`{}`) can't start a conversation. Only messages and button presses with a sender and a chat can; start it from a command, message or callback route.",
                    self.kind(),
                ),
            ));
        }

        let routers = laravel::resolve::<Routers>().await?;

        if !routers
            .0
            .get(self.bot_name())
            .is_some_and(|bot| bot.registered(C::NAME).is_some())
        {
            return Err(laravel::abort_with(
                500,
                format!(
                    "The `{}` conversation isn't registered on the `{}` Telegram bot. Add `bot.conversation::<{}>()` to the bot's routes.",
                    C::NAME,
                    self.bot_name(),
                    type_name::<C>(),
                ),
            ));
        }

        if self.running_conversation() == Some(C::NAME) {
            return Err(laravel::abort_with(
                500,
                format!(
                    "The `{}` conversation is already handling this update, so it can't start again. Check ctx.conversation_active() before calling ctx.start(..).",
                    C::NAME,
                ),
            ));
        }

        let intent = match conversation.start(self.clone()).await? {
            Flow::Wait => Intent::Start {
                name: C::NAME,
                state: serde_json::to_value(&conversation)?,
                timeout: C::TIMEOUT,
            },
            Flow::End | Flow::Pass => Intent::End(Ended::Replaced),
        };

        self.record(intent);

        Ok(())
    }

    /// Opens `menu` for the person behind this update: sends it, drawn from `render`, in the
    /// update's chat and forum topic, then saves its state keyed by the new message.
    ///
    /// Fails with a hint when the menu isn't registered on this bot, or the update has no sender or chat.
    pub async fn open<M: Menu>(&self, menu: M) -> laravel::Result<()> {
        crate::menu::send(self, menu).await
    }

    /// Ends the conversation the person behind this update is in, if any, once the update has been handled without an error.
    pub async fn end_conversation(&self) -> laravel::Result<()> {
        self.record(Intent::End(Ended::Cancelled));

        Ok(())
    }

    /// Whether the person behind this update is in a conversation, such as one this update is answering.
    pub async fn conversation_active(&self) -> laravel::Result<bool> {
        if self.running_conversation().is_some() {
            return Ok(true);
        }

        let Some(key) = ConversationKey::for_update(self) else {
            return Ok(false);
        };

        Ok(store::load(&key).await?.is_some())
    }

    fn record(&self, intent: Intent) {
        let mut conversations = self.0.conversations.lock().unwrap();

        conversations.intent = Some((intent, conversations.running));
    }

    /// Takes the start or end recorded during this update, with the conversation whose step recorded it.
    pub(crate) fn take_intent(&self) -> Option<(Intent, Option<&'static str>)> {
        self.0.conversations.lock().unwrap().intent.take()
    }

    pub(crate) fn running_conversation(&self) -> Option<&'static str> {
        self.0.conversations.lock().unwrap().running
    }

    pub(crate) fn set_running_conversation(&self, name: Option<&'static str>) {
        self.0.conversations.lock().unwrap().running = name;
    }

    pub(crate) fn missing(&self, problem: &str, call: &str) -> laravel::Error {
        laravel::abort_with(
            500,
            format!(
                "This Telegram update (`{}`) {problem}. Check ctx.update() before calling {call}.",
                self.kind(),
            ),
        )
    }

    /// The update's kind as Telegram names it, such as `edited_channel_post`.
    pub(crate) fn kind(&self) -> String {
        serde_json::to_value(&self.0.update.content)
            .ok()
            .and_then(|content| content.as_object()?.keys().next().cloned())
            .unwrap_or_else(|| "unknown".to_owned())
    }
}

/// The message an update carries, for every kind that is a message.
fn incoming_message(content: &UpdateContent) -> Option<&Message> {
    match content {
        UpdateContent::Message(message)
        | UpdateContent::EditedMessage(message)
        | UpdateContent::ChannelPost(message)
        | UpdateContent::EditedChannelPost(message)
        | UpdateContent::BusinessMessage(message)
        | UpdateContent::EditedBusinessMessage(message)
        | UpdateContent::GuestMessage(message) => Some(message),
        _ => None,
    }
}
