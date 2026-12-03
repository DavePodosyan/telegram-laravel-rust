use std::future::IntoFuture;

use frankenstein::methods::EditMessageTextParams;
use frankenstein::types::{InlineKeyboardMarkup, LinkPreviewOptions, MaybeInaccessibleMessage, ReplyMarkup};
use frankenstein::updates::UpdateContent;
use frankenstein::{AsyncTelegramApi, ParseMode};

use crate::client::describe;
use crate::context::Context;
use crate::reply::{BoxFuture, IntoReplyMarkup};

/// An `editMessageText` of the message whose button was pressed, sent when awaited.
#[must_use = "a message is edited only when awaited"]
pub struct EditBuilder {
    ctx: Context,
    text: String,
    parse_mode: Option<ParseMode>,
    keyboard: Option<laravel::Result<ReplyMarkup>>,
    no_preview: bool,
}

/// The message an edit changes.
enum Target {
    Chat {
        chat_id: i64,
        message_id: i32,
        business_connection_id: Option<String>,
    },
    Inline(String),
}

impl EditBuilder {
    pub(crate) fn new(ctx: Context, text: String) -> Self {
        Self {
            ctx,
            text,
            parse_mode: None,
            keyboard: None,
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

    /// Puts these inline buttons on the message; `Keyboard::new()` removes them. When the keyboard
    /// can't be built or isn't inline, awaiting the edit fails before anything is sent.
    pub fn keyboard(mut self, markup: impl IntoReplyMarkup) -> Self {
        self.keyboard = Some(markup.into_reply_markup());
        self
    }

    pub fn no_preview(mut self) -> Self {
        self.no_preview = true;
        self
    }

    fn target(&self) -> laravel::Result<Target> {
        let UpdateContent::CallbackQuery(query) = &self.ctx.update().content else {
            return Err(self.ctx.missing("isn't a button press on a message", "ctx.edit()"));
        };

        match (&query.message, &query.inline_message_id) {
            (Some(MaybeInaccessibleMessage::Message(message)), _) => Ok(Target::Chat {
                chat_id: message.chat.id,
                message_id: message.message_id,
                business_connection_id: message.business_connection_id.clone(),
            }),
            (Some(MaybeInaccessibleMessage::InaccessibleMessage(message)), _) => Ok(Target::Chat {
                chat_id: message.chat.id,
                message_id: message.message_id,
                business_connection_id: None,
            }),
            (None, Some(id)) => Ok(Target::Inline(id.clone())),
            (None, None) => Err(self.ctx.missing("isn't a button press on a message", "ctx.edit()")),
        }
    }
}

fn inline_keyboard(markup: ReplyMarkup) -> laravel::Result<InlineKeyboardMarkup> {
    match markup {
        ReplyMarkup::InlineKeyboardMarkup(markup) => Ok(markup),
        _ => Err(laravel::abort_with(
            500,
            "An edited message can only carry inline buttons. Pass a Keyboard, or an InlineKeyboardMarkup, to .keyboard(..).",
        )),
    }
}

/// Telegram's answer to an edit that changes nothing, which counts as success.
pub(crate) fn not_modified(error: &frankenstein::Error) -> bool {
    matches!(
        error,
        frankenstein::Error::Api(response)
            if response.error_code == 400 && response.description.contains("message is not modified")
    )
}

impl IntoFuture for EditBuilder {
    type Output = laravel::Result<()>;
    type IntoFuture = BoxFuture<()>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let target = self.target()?;
            let keyboard = self.keyboard.transpose()?.map(inline_keyboard).transpose()?;
            let builder = EditMessageTextParams::builder()
                .text(self.text)
                .maybe_parse_mode(self.parse_mode)
                .maybe_reply_markup(keyboard)
                .maybe_link_preview_options(self.no_preview.then_some(LinkPreviewOptions::DISABLED));
            let params = match target {
                Target::Chat {
                    chat_id,
                    message_id,
                    business_connection_id,
                } => builder
                    .chat_id(chat_id)
                    .message_id(message_id)
                    .maybe_business_connection_id(business_connection_id)
                    .build(),
                Target::Inline(id) => builder.inline_message_id(id).build(),
            };

            match self.ctx.api().edit_message_text(&params).await {
                Ok(_) => Ok(()),
                Err(error) if not_modified(&error) => Ok(()),
                Err(error) => Err(laravel::abort_with(500, describe(&error))),
            }
        })
    }
}
