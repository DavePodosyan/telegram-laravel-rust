use frankenstein::types::{
    InlineKeyboardButton, InlineKeyboardMarkup, KeyboardButton, ReplyKeyboardMarkup, ReplyKeyboardRemove, ReplyMarkup,
};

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
    /// A button that sends `value` back when pressed, for a [`bot.callback_data(..)`](crate::Bot::callback_data) route.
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

/// A keyboard that replaces the person's own, built row by row.
///
/// Pressing a text button sends its label as a message, which a
/// [`bot.text(..)`](crate::Bot::text) route can handle.
///
/// ```
/// # use telegram_laravel::{KeyButton, ReplyKeyboard};
/// let keyboard = ReplyKeyboard::new()
///     .row(["⚙️ Settings", "❓ Help"])
///     .row([KeyButton::contact("Share my number")])
///     .resize()
///     .placeholder("Pick one");
/// ```
#[derive(Clone, Default)]
#[must_use]
pub struct ReplyKeyboard {
    rows: Vec<Vec<KeyButton>>,
    persistent: bool,
    resize: bool,
    one_time: bool,
    selective: bool,
    placeholder: Option<String>,
}

impl ReplyKeyboard {
    /// A keyboard without buttons.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a row of buttons below the earlier ones. Strings become text buttons.
    pub fn row<B: Into<KeyButton>>(mut self, buttons: impl IntoIterator<Item = B>) -> Self {
        self.rows.push(buttons.into_iter().map(Into::into).collect());
        self
    }

    /// Fits the keyboard to its buttons instead of the default height.
    pub fn resize(mut self) -> Self {
        self.resize = true;
        self
    }

    /// Hides the keyboard after one press.
    pub fn one_time(mut self) -> Self {
        self.one_time = true;
        self
    }

    /// Keeps the keyboard shown when the person closes it.
    pub fn persistent(mut self) -> Self {
        self.persistent = true;
        self
    }

    /// The hint shown in the input field while the keyboard is visible.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// Shows the keyboard only to the people the message mentions or replies to.
    pub fn selective(mut self) -> Self {
        self.selective = true;
        self
    }

    /// What to send as `.keyboard(..)` to take the keyboard away.
    pub fn remove() -> ReplyKeyboardRemove {
        ReplyKeyboardRemove::builder().remove_keyboard(true).build()
    }
}

impl IntoReplyMarkup for ReplyKeyboard {
    fn into_reply_markup(self) -> laravel::Result<ReplyMarkup> {
        let keyboard = self
            .rows
            .into_iter()
            .map(|row| row.into_iter().map(|button| button.0).collect())
            .collect();

        Ok(ReplyMarkup::ReplyKeyboardMarkup(
            ReplyKeyboardMarkup::builder()
                .keyboard(keyboard)
                .maybe_is_persistent(self.persistent.then_some(true))
                .maybe_resize_keyboard(self.resize.then_some(true))
                .maybe_one_time_keyboard(self.one_time.then_some(true))
                .maybe_selective(self.selective.then_some(true))
                .maybe_input_field_placeholder(self.placeholder)
                .build(),
        ))
    }
}

/// One button of a [`ReplyKeyboard`]. A `&str` or `String` converts to a text button.
#[derive(Clone)]
pub struct KeyButton(KeyboardButton);

impl KeyButton {
    /// A button that sends its label as a message.
    pub fn text(text: impl Into<String>) -> Self {
        Self(KeyboardButton::builder().text(text).build())
    }

    /// A button that sends the person's phone number after they agree.
    pub fn contact(text: impl Into<String>) -> Self {
        Self(KeyboardButton::builder().text(text).request_contact(true).build())
    }

    /// A button that sends the person's location after they agree.
    pub fn location(text: impl Into<String>) -> Self {
        Self(KeyboardButton::builder().text(text).request_location(true).build())
    }
}

impl From<&str> for KeyButton {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl From<&String> for KeyButton {
    fn from(text: &String) -> Self {
        Self::text(text)
    }
}

impl From<String> for KeyButton {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}
