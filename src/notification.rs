//! Laravel notifications sent through Telegram: the channel and the message it sends.

use frankenstein::AsyncTelegramApi;
use frankenstein::ParseMode;
use frankenstein::input_file::FileUpload;
use frankenstein::types::{ChatId, ReplyMarkup};
use laravel::notification;
use serde::{Deserialize, Serialize};

use crate::client::Client;
use crate::errors::{TelegramError, into_laravel};
use crate::media::{Media, MediaKind, send_file};
use crate::reply::{IntoReplyMarkup, Outgoing, message_params};
use crate::telegram::Telegram;

/// The Laravel notification channel that sends a [`TelegramMessage`] to a chat.
///
/// Its route is the chat to send to: a notifiable implements `Receives<TelegramChannel>`, returning
/// the chat's ID or a channel's `@username`, or `None` to skip the notifiable. Messages go out
/// through the bots registered with [`TelegramServiceProvider`](crate::TelegramServiceProvider),
/// paced to Telegram's flood limits like any other call.
#[derive(Clone, Copy, Debug)]
pub struct TelegramChannel;

#[notification::channel(name = "telegram-laravel")]
impl TelegramChannel {
    async fn send(chat: ChatId, message: TelegramMessage) -> laravel::Result<()> {
        let telegram = laravel::resolve::<Telegram>().await?;
        let client = match &message.bot {
            Some(name) => telegram.bot(name),
            None => Client::clone(&telegram),
        };
        let outgoing = Outgoing {
            chat_id: chat.clone(),
            topic_id: None,
            parse_mode: message.parse_mode,
            reply_markup: message.reply_markup,
            silent: message.silent,
        };

        let sent = match (message.kind, message.file) {
            (None, _) => {
                let params = message_params(outgoing, message.text.unwrap_or_default(), message.no_preview);
                client.send_message(&params).await.map(drop)
            }
            (Some(kind), Some(file)) => send_file(&client, outgoing, kind, file, message.caption)
                .await
                .map(drop),
            (Some(_), None) => return Err(laravel::Error::msg("The Telegram file message has no file to send.")),
        };
        let Err(error) = sent else {
            return Ok(());
        };

        // Pacing gives up with a 429 once the flood limit needs a longer wait than the bot's budget.
        // A queued notification should go back on the queue instead: the worker releases a job whose
        // error is `TooManyAttempts` without using up a try. (Laravel's `delivery::Refused`, which
        // would say the same, isn't public.)
        // If the check itself fails (the cache is down), Telegram's error is the one to report.
        if error.is_rate_limited()
            && client.paced
            && let Ok(Err(too_many)) = client.pace(chat).await
        {
            return Err(laravel::Error::from(too_many));
        }

        Err(into_laravel(error))
    }

    fn check(message: &TelegramMessage) -> laravel::Result<()> {
        message.validate()
    }
}

/// A Telegram message a notification sends: text, or a file with a caption.
///
/// It is plain data, so it can be queued. Building never fails; a problem such as a keyboard
/// whose button data is too long surfaces when the notification is checked or sent.
///
/// Its serialized form is stored in queued jobs, so a job queued by an older version must still
/// load: add fields only with `#[serde(default)]`, and only ever add `MediaKind` variants, never
/// rename them.
///
/// ```
/// use telegram_laravel::{Button, Keyboard, TelegramMessage};
///
/// let message = TelegramMessage::text("<b>Paid</b>")
///     .html()
///     .silent()
///     .keyboard(Keyboard::new().row([Button::url("Open", "https://example.com")]));
/// assert_eq!(message.method(), "sendMessage");
/// ```
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelegramMessage {
    /// What is sent: `None` for text, the file's kind otherwise.
    #[serde(default)]
    pub(crate) kind: Option<MediaKind>,
    /// The words of a text message.
    #[serde(default)]
    pub(crate) text: Option<String>,
    /// The file of a file message: an ID or URL (a path fails validation).
    #[serde(default)]
    pub(crate) file: Option<FileUpload>,
    /// The caption of a file message.
    #[serde(default)]
    pub(crate) caption: Option<String>,
    /// How the text or caption is formatted.
    #[serde(default)]
    pub(crate) parse_mode: Option<ParseMode>,
    /// The keyboard, when it could be built.
    #[serde(default)]
    pub(crate) reply_markup: Option<ReplyMarkup>,
    /// Why the keyboard couldn't be built, reported by `validate`.
    #[serde(default)]
    pub(crate) keyboard_error: Option<String>,
    /// Deliver without a notification sound.
    #[serde(default)]
    pub(crate) silent: bool,
    /// Text messages only: don't preview links.
    #[serde(default)]
    pub(crate) no_preview: bool,
    /// The configured bot to send with; `None` for the default bot.
    #[serde(default)]
    pub(crate) bot: Option<String>,
}

macro_rules! file_constructors {
    ($($name:ident => $kind:ident, $doc:literal;)*) => {$(
        #[doc = $doc]
        pub fn $name(file: impl Into<Media>) -> Self {
            Self::with_file(MediaKind::$kind, file.into())
        }
    )*};
}

impl TelegramMessage {
    fn empty() -> Self {
        Self {
            kind: None,
            text: None,
            file: None,
            caption: None,
            parse_mode: None,
            reply_markup: None,
            keyboard_error: None,
            silent: false,
            no_preview: false,
            bot: None,
        }
    }

    fn with_file(kind: MediaKind, file: Media) -> Self {
        Self {
            kind: Some(kind),
            file: Some(file.into_upload()),
            ..Self::empty()
        }
    }

    /// A text message.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::empty()
        }
    }

    file_constructors! {
        photo => Photo, "A photo, from a URL or file ID.";
        document => Document, "A document, from a URL or file ID.";
        video => Video, "A video, from a URL or file ID.";
        audio => Audio, "An audio file, from a URL or file ID.";
        voice => Voice, "A voice message, from a URL or file ID.";
        animation => Animation, "An animation, from a URL or file ID.";
    }

    /// Sets the caption of a file message.
    #[must_use]
    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    /// Formats the text or caption as HTML.
    #[must_use]
    pub fn html(mut self) -> Self {
        self.parse_mode = Some(ParseMode::Html);
        self
    }

    /// Formats the text or caption as MarkdownV2.
    #[must_use]
    pub fn markdown(mut self) -> Self {
        self.parse_mode = Some(ParseMode::MarkdownV2);
        self
    }

    /// Sends `markup` with the message. When it can't be built, checking or sending fails.
    #[must_use]
    pub fn keyboard(mut self, markup: impl IntoReplyMarkup) -> Self {
        match markup.into_reply_markup() {
            Ok(markup) => {
                self.reply_markup = Some(markup);
                self.keyboard_error = None;
            }
            Err(error) => {
                self.reply_markup = None;
                self.keyboard_error = Some(error.to_string());
            }
        }
        self
    }

    /// Delivers the message without a notification sound.
    #[must_use]
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }

    /// Doesn't preview links in a text message.
    #[must_use]
    pub fn no_preview(mut self) -> Self {
        self.no_preview = true;
        self
    }

    /// Sends with the configured bot called `name` instead of the default bot.
    #[must_use]
    pub fn bot(mut self, name: impl Into<String>) -> Self {
        self.bot = Some(name.into());
        self
    }

    /// The text, or the caption of a file.
    pub fn body(&self) -> Option<&str> {
        self.text.as_deref().or(self.caption.as_deref())
    }

    /// The Telegram method this message is sent with, such as `sendPhoto`.
    pub fn method(&self) -> &'static str {
        match self.kind {
            None => "sendMessage",
            Some(MediaKind::Photo) => "sendPhoto",
            Some(MediaKind::Document) => "sendDocument",
            Some(MediaKind::Video) => "sendVideo",
            Some(MediaKind::Audio) => "sendAudio",
            Some(MediaKind::Voice) => "sendVoice",
            Some(MediaKind::Animation) => "sendAnimation",
        }
    }

    /// The configured bot this message is sent with, when not the default.
    pub fn bot_name(&self) -> Option<&str> {
        self.bot.as_deref()
    }

    /// The file ID or URL of a file message.
    pub fn file(&self) -> Option<&str> {
        match self.file.as_ref()? {
            FileUpload::String(id_or_url) => Some(id_or_url),
            FileUpload::InputFile(_) => None,
        }
    }

    /// The keyboard, when one was set and could be built.
    pub fn keyboard_markup(&self) -> Option<&ReplyMarkup> {
        self.reply_markup.as_ref()
    }

    /// Whether the message is delivered without a notification sound.
    pub fn is_silent(&self) -> bool {
        self.silent
    }

    /// Why this message can't be sent, checked before it is queued.
    pub(crate) fn validate(&self) -> laravel::Result<()> {
        if let Some(error) = &self.keyboard_error {
            return Err(laravel::Error::msg(error.clone()));
        }
        if let Some(FileUpload::InputFile(file)) = &self.file {
            return Err(laravel::Error::msg(format!(
                "A Telegram notification can't upload {} from disk, because the queue worker may not have it. Send a URL or file ID instead.",
                file.path.display()
            )));
        }
        if self.kind.is_none() && self.caption.is_some() {
            return Err(laravel::Error::msg(
                "caption(..) applies to file messages; put the words in TelegramMessage::text(..)",
            ));
        }
        if self.kind.is_some() && self.no_preview {
            return Err(laravel::Error::msg("no_preview() applies to text messages"));
        }
        Ok(())
    }
}
