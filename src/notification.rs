//! The message a notification sends through Telegram.

use frankenstein::ParseMode;
use frankenstein::input_file::FileUpload;
use frankenstein::types::ReplyMarkup;
use serde::{Deserialize, Serialize};

use crate::media::{Media, MediaKind};
use crate::reply::IntoReplyMarkup;

/// A Telegram message a notification sends: text, or a file with a caption.
///
/// It is plain data, so it can be queued. Building never fails; a problem such as a keyboard
/// whose button data is too long surfaces when the notification is checked or sent.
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
    pub(crate) kind: Option<MediaKind>,
    /// The words of a text message.
    pub(crate) text: Option<String>,
    /// The file of a file message: an ID or URL (a path fails validation).
    pub(crate) file: Option<FileUpload>,
    /// The caption of a file message.
    pub(crate) caption: Option<String>,
    /// How the text or caption is formatted.
    pub(crate) parse_mode: Option<ParseMode>,
    /// The keyboard, when it could be built.
    pub(crate) reply_markup: Option<ReplyMarkup>,
    /// Why the keyboard couldn't be built, reported by `validate`.
    pub(crate) keyboard_error: Option<String>,
    /// Deliver without a notification sound.
    pub(crate) silent: bool,
    /// Text messages only: don't preview links.
    pub(crate) no_preview: bool,
    /// The configured bot to send with; `None` for the default bot.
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
