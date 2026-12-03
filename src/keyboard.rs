use frankenstein::types::{InlineKeyboardButton, InlineKeyboardMarkup, ReplyMarkup};

use crate::callback_data::{self, CallbackData};
use crate::reply::IntoReplyMarkup;

/// Buttons under a message, built row by row.
///
/// ```
/// # use serde::{Deserialize, Serialize};
/// # use telegram_laravel::{Button, CallbackData, Keyboard};
/// # #[derive(Serialize, Deserialize)]
/// # struct Vote { poll: u32 }
/// # impl CallbackData for Vote { const PREFIX: &'static str = "vote"; }
/// let keyboard = Keyboard::new()
///     .row([Button::data("Yes", Vote { poll: 7 })])
///     .row([Button::url("Read more", "https://example.com")]);
/// ```
#[derive(Clone, Default)]
#[must_use]
pub struct Keyboard {
    rows: Vec<Vec<Button>>,
}

impl Keyboard {
    /// A keyboard without buttons. Sending it in an edit removes the message's buttons.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a row of buttons below the earlier ones.
    pub fn row(mut self, buttons: impl IntoIterator<Item = Button>) -> Self {
        self.rows.push(buttons.into_iter().collect());
        self
    }

    /// Each row's buttons as (label, data) pairs, failing like a send would on a button whose data can't be encoded.
    pub(crate) fn rows(&self) -> laravel::Result<Vec<Vec<(&str, &str)>>> {
        self.rows
            .iter()
            .map(|row| row.iter().map(Button::parts).collect())
            .collect()
    }

    pub(crate) fn into_inline(self) -> laravel::Result<InlineKeyboardMarkup> {
        let inline_keyboard = self
            .rows
            .into_iter()
            .map(|row| row.into_iter().map(Button::build).collect())
            .collect::<laravel::Result<_>>()?;

        Ok(InlineKeyboardMarkup::builder().inline_keyboard(inline_keyboard).build())
    }
}

impl IntoReplyMarkup for Keyboard {
    fn into_reply_markup(self) -> laravel::Result<ReplyMarkup> {
        self.into_inline().map(ReplyMarkup::InlineKeyboardMarkup)
    }
}

/// One inline button.
///
/// Building a button never fails. When its data can't be encoded, the reply that sends it fails
/// with the reason before anything is sent.
#[derive(Clone)]
pub struct Button {
    text: String,
    action: Action,
}

#[derive(Clone)]
enum Action {
    Data(Result<String, String>),
    Url(String),
}

impl Button {
    /// A button that sends `value` back when pressed, for a [`bot.callback_data::<T>(..)`](crate::Bot::callback_data) route.
    pub fn data(text: impl Into<String>, value: impl CallbackData) -> Self {
        Self {
            text: text.into(),
            action: Action::Data(callback_data::encode(&value).map_err(|error| error.to_string())),
        }
    }

    /// A button that opens `url`.
    pub fn url(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            action: Action::Url(url.into()),
        }
    }

    /// A button that sends `data` back as is, for a [`bot.callback(prefix, ..)`](crate::Bot::callback) route.
    pub fn raw(text: impl Into<String>, data: &str) -> Self {
        Self {
            text: text.into(),
            action: Action::Data(Ok(data.to_owned())),
        }
    }

    /// The label and the encoded callback data or URL.
    fn parts(&self) -> laravel::Result<(&str, &str)> {
        let data = match &self.action {
            Action::Data(Ok(data)) | Action::Url(data) => data,
            Action::Data(Err(error)) => return Err(laravel::abort_with(500, error.clone())),
        };

        Ok((&self.text, data))
    }

    fn build(self) -> laravel::Result<InlineKeyboardButton> {
        let button = InlineKeyboardButton::builder().text(self.text);

        Ok(match self.action {
            Action::Data(Ok(data)) => button.callback_data(data).build(),
            Action::Data(Err(error)) => return Err(laravel::abort_with(500, error)),
            Action::Url(url) => button.url(url).build(),
        })
    }
}
