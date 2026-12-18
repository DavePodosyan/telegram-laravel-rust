use std::future::IntoFuture;
use std::pin::Pin;

use frankenstein::AsyncTelegramApi;
use frankenstein::ParseMode;
use frankenstein::methods::{AnswerCallbackQueryParams, SendMessageParams};
use frankenstein::types::{
    ChatId, ForceReply, InlineKeyboardMarkup, LinkPreviewOptions, Message, ReplyKeyboardMarkup, ReplyKeyboardRemove,
    ReplyMarkup,
};
use frankenstein::updates::UpdateContent;

use crate::client::describe;
use crate::context::Context;
use crate::errors::into_laravel;

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;

/// Any keyboard frankenstein offers, or a [`Keyboard`](crate::Keyboard), so `.keyboard(...)` takes it without wrapping.
pub trait IntoReplyMarkup {
    /// The markup to send, or why it can't be built, such as a button whose data doesn't fit.
    fn into_reply_markup(self) -> laravel::Result<ReplyMarkup>;
}

impl IntoReplyMarkup for ReplyMarkup {
    fn into_reply_markup(self) -> laravel::Result<ReplyMarkup> {
        Ok(self)
    }
}

macro_rules! into_reply_markup {
    ($($markup:ident),*) => {$(
        impl IntoReplyMarkup for $markup {
            fn into_reply_markup(self) -> laravel::Result<ReplyMarkup> {
                Ok(ReplyMarkup::$markup(self))
            }
        }
    )*};
}

into_reply_markup!(
    InlineKeyboardMarkup,
    ReplyKeyboardMarkup,
    ReplyKeyboardRemove,
    ForceReply
);

/// A `sendMessage` to the update's chat, sent when awaited.
#[must_use = "a reply is sent only when awaited"]
pub struct ReplyBuilder {
    ctx: Context,
    text: String,
    parse_mode: Option<ParseMode>,
    keyboard: Option<laravel::Result<ReplyMarkup>>,
    silent: bool,
    no_preview: bool,
}

impl ReplyBuilder {
    pub(crate) fn new(ctx: Context, text: String) -> Self {
        Self {
            ctx,
            text,
            parse_mode: None,
            keyboard: None,
            silent: false,
            no_preview: false,
        }
    }

    pub fn html(mut self) -> Self {
        self.parse_mode = Some(ParseMode::Html);
        self
    }

    pub fn markdown(mut self) -> Self {
        self.parse_mode = Some(ParseMode::MarkdownV2);
        self
    }

    /// Sends `markup` with the message. When it can't be built, awaiting the reply fails before anything is sent.
    pub fn keyboard(mut self, markup: impl IntoReplyMarkup) -> Self {
        self.keyboard = Some(markup.into_reply_markup());
        self
    }

    /// Delivers the message without a notification sound.
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }

    pub fn no_preview(mut self) -> Self {
        self.no_preview = true;
        self
    }
}

impl IntoFuture for ReplyBuilder {
    type Output = laravel::Result<Message>;
    type IntoFuture = BoxFuture<Message>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let outgoing = Outgoing {
                reply_markup: self.keyboard.transpose()?,
                chat_id: self.ctx.chat_id()?.into(),
                topic_id: self.ctx.topic_id(),
                parse_mode: self.parse_mode,
                silent: self.silent,
            };
            let params = message_params(outgoing, self.text, self.no_preview);
            let response = self.ctx.api().send_message(&params).await.map_err(into_laravel)?;

            Ok(response.result)
        })
    }
}

/// Where a message goes and how it's delivered, shared by text and file sends.
pub(crate) struct Outgoing {
    pub chat_id: ChatId,
    pub topic_id: Option<i32>,
    pub parse_mode: Option<ParseMode>,
    pub reply_markup: Option<ReplyMarkup>,
    pub silent: bool,
}

/// The `sendMessage` request for `text`, as replies and notifications send it.
pub(crate) fn message_params(outgoing: Outgoing, text: String, no_preview: bool) -> SendMessageParams {
    SendMessageParams::builder()
        .chat_id(outgoing.chat_id)
        .maybe_message_thread_id(outgoing.topic_id)
        .text(text)
        .maybe_parse_mode(outgoing.parse_mode)
        .maybe_reply_markup(outgoing.reply_markup)
        .maybe_disable_notification(outgoing.silent.then_some(true))
        .maybe_link_preview_options(no_preview.then_some(LinkPreviewOptions::DISABLED))
        .build()
}

/// An `answerCallbackQuery` for the update's callback query, sent when awaited.
#[must_use = "a callback query is answered only when awaited"]
pub struct AnswerCallbackBuilder {
    ctx: Context,
    text: Option<String>,
    alert: bool,
}

impl AnswerCallbackBuilder {
    pub(crate) fn new(ctx: Context) -> Self {
        Self {
            ctx,
            text: None,
            alert: false,
        }
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Shows the text in a dialog instead of a toast.
    pub fn alert(mut self) -> Self {
        self.alert = true;
        self
    }
}

impl IntoFuture for AnswerCallbackBuilder {
    type Output = laravel::Result<()>;
    type IntoFuture = BoxFuture<()>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let UpdateContent::CallbackQuery(query) = &self.ctx.update().content else {
                return Err(laravel::abort_with(
                    500,
                    "ctx.answer_callback() needs a callback query update. Check ctx.update() before calling it.",
                ));
            };
            let params = AnswerCallbackQueryParams::builder()
                .callback_query_id(query.id.clone())
                .maybe_text(self.text)
                .maybe_show_alert(self.alert.then_some(true))
                .build();
            self.ctx
                .api()
                .answer_callback_query(&params)
                .await
                .map_err(into_laravel)?;
            self.ctx.mark_answered();

            Ok(())
        })
    }
}

/// Answers the update's callback query without text, unless something answered it already.
///
/// A failure is logged at debug level: the spinner stops on its own after a while.
pub(crate) async fn answer_if_needed(ctx: &Context) {
    let UpdateContent::CallbackQuery(query) = &ctx.update().content else {
        return;
    };

    if ctx.answered() {
        return;
    }

    let params = AnswerCallbackQueryParams::builder()
        .callback_query_id(query.id.clone())
        .build();

    match ctx.api().answer_callback_query(&params).await {
        Ok(_) => ctx.mark_answered(),
        Err(error) => tracing::debug!(
            bot = ctx.bot_name(),
            update_id = ctx.update().update_id,
            error = %describe(&error),
            "Couldn't answer the Telegram callback query automatically"
        ),
    }
}
