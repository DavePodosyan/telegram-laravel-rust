use std::future::IntoFuture;
use std::path::{Path, PathBuf};

use frankenstein::AsyncTelegramApi;
use frankenstein::ParseMode;
use frankenstein::input_file::FileUpload;
use frankenstein::methods::{
    SendAnimationParams, SendAudioParams, SendDocumentParams, SendPhotoParams, SendVideoParams, SendVoiceParams,
};
use frankenstein::types::{ChatId, Message, ReplyMarkup};
use serde::{Deserialize, Serialize};

use crate::client::{Client, api_error};
use crate::errors::into_laravel;
use crate::files::FileRef;
use crate::reply::{BoxFuture, IntoReplyMarkup, Outgoing};

/// A file to send: a file ID or URL, which Telegram fetches itself, or a path to upload from disk.
///
/// Anything a send method takes as `file` converts into it: `&str`, `String`, `&Path`, `PathBuf`,
/// a received [`FileRef`], or frankenstein's `FileUpload`. A string is an ID or URL, never a path.
#[derive(Clone, Debug)]
pub struct Media(FileUpload);

impl Media {
    pub(crate) fn into_upload(self) -> FileUpload {
        self.0
    }
}

impl From<&str> for Media {
    fn from(id_or_url: &str) -> Self {
        Self(FileUpload::String(id_or_url.to_owned()))
    }
}

impl From<String> for Media {
    fn from(id_or_url: String) -> Self {
        Self(FileUpload::String(id_or_url))
    }
}

impl From<&Path> for Media {
    fn from(path: &Path) -> Self {
        Self::from(path.to_path_buf())
    }
}

impl From<&String> for Media {
    fn from(id_or_url: &String) -> Self {
        Self::from(id_or_url.as_str())
    }
}

impl From<&PathBuf> for Media {
    fn from(path: &PathBuf) -> Self {
        Self::from(path.as_path())
    }
}

impl From<PathBuf> for Media {
    fn from(path: PathBuf) -> Self {
        Self(FileUpload::from(path))
    }
}

impl From<&FileRef> for Media {
    fn from(file: &FileRef) -> Self {
        Self(FileUpload::String(file.id.clone()))
    }
}

impl From<FileRef> for Media {
    fn from(file: FileRef) -> Self {
        Self(FileUpload::String(file.id))
    }
}

impl From<FileUpload> for Media {
    fn from(file: FileUpload) -> Self {
        Self(file)
    }
}

// Stored in queued `TelegramMessage` jobs: only ever add variants, never rename or remove them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum MediaKind {
    Photo,
    Document,
    Video,
    Audio,
    Voice,
    Animation,
}

/// A file send, such as `sendPhoto`, sent when awaited.
#[must_use = "a file is sent only when awaited"]
pub struct MediaBuilder {
    client: Client,
    chat_id: laravel::Result<ChatId>,
    topic_id: Option<i32>,
    kind: MediaKind,
    file: FileUpload,
    caption: Option<String>,
    parse_mode: Option<ParseMode>,
    keyboard: Option<laravel::Result<ReplyMarkup>>,
    silent: bool,
}

impl MediaBuilder {
    pub(crate) fn new(
        client: Client,
        chat_id: laravel::Result<ChatId>,
        topic_id: Option<i32>,
        kind: MediaKind,
        file: Media,
    ) -> Self {
        Self {
            client,
            chat_id,
            topic_id,
            kind,
            file: file.0,
            caption: None,
            parse_mode: None,
            keyboard: None,
            silent: false,
        }
    }

    /// Sets the caption shown under the file.
    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    /// Formats the caption as HTML.
    pub fn html(mut self) -> Self {
        self.parse_mode = Some(ParseMode::Html);
        self
    }

    /// Formats the caption as MarkdownV2.
    pub fn markdown(mut self) -> Self {
        self.parse_mode = Some(ParseMode::MarkdownV2);
        self
    }

    /// Sends `markup` with the file. When it can't be built, awaiting fails before anything is sent.
    pub fn keyboard(mut self, markup: impl IntoReplyMarkup) -> Self {
        self.keyboard = Some(markup.into_reply_markup());
        self
    }

    /// Delivers the file without a notification sound.
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }
}

impl IntoFuture for MediaBuilder {
    type Output = laravel::Result<Message>;
    type IntoFuture = BoxFuture<Message>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let outgoing = Outgoing {
                chat_id: self.chat_id?,
                topic_id: self.topic_id,
                parse_mode: self.parse_mode,
                reply_markup: self.keyboard.transpose()?,
                silent: self.silent,
            };
            let message = send_file(&self.client, outgoing, self.kind, self.file, self.caption).await;

            message.map_err(into_laravel)
        })
    }
}

/// Sends `file` as a `kind` message through `client`, as file builders and notifications send it.
pub(crate) async fn send_file(
    client: &Client,
    outgoing: Outgoing,
    kind: MediaKind,
    file: FileUpload,
    caption: Option<String>,
) -> Result<Message, frankenstein::Error> {
    let path = upload_path(&file);

    macro_rules! send {
        ($params:ident, $file:ident, $method:ident) => {{
            let params = $params::builder()
                .chat_id(outgoing.chat_id)
                .maybe_message_thread_id(outgoing.topic_id)
                .$file(file)
                .maybe_caption(caption)
                .maybe_parse_mode(outgoing.parse_mode)
                .maybe_reply_markup(outgoing.reply_markup)
                .maybe_disable_notification(outgoing.silent.then_some(true))
                .build();
            client.$method(&params).await
        }};
    }

    let response = match kind {
        MediaKind::Photo => send!(SendPhotoParams, photo, send_photo),
        MediaKind::Document => send!(SendDocumentParams, document, send_document),
        MediaKind::Video => send!(SendVideoParams, video, send_video),
        MediaKind::Audio => send!(SendAudioParams, audio, send_audio),
        MediaKind::Voice => send!(SendVoiceParams, voice, send_voice),
        MediaKind::Animation => send!(SendAnimationParams, animation, send_animation),
    };

    response
        .map(|response| response.result)
        .map_err(|error| name_path(error, path))
}

fn upload_path(file: &FileUpload) -> Option<PathBuf> {
    match file {
        FileUpload::InputFile(file) => Some(file.path.clone()),
        FileUpload::String(_) => None,
    }
}

/// Frankenstein's read error doesn't say which file it couldn't read.
fn name_path(error: frankenstein::Error, path: Option<PathBuf>) -> frankenstein::Error {
    match (error, path) {
        (frankenstein::Error::ReadFile(cause), Some(path)) => {
            api_error(&format!("Couldn't read {} to upload it: {cause}.", path.display()))
        }
        (error, _) => error,
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn missing_path_error_names_the_file() {
        let error = frankenstein::Error::ReadFile(io::Error::from(io::ErrorKind::NotFound));

        let named = name_path(error, Some(PathBuf::from("missing.jpg")));

        assert!(matches!(&named, frankenstein::Error::Api(response) if response.error_code == 0));
        assert!(named.to_string().contains("missing.jpg"), "{named}");
    }

    #[test]
    fn other_errors_pass_through() {
        let error = name_path(api_error("boom"), Some(PathBuf::from("a.jpg")));

        assert!(error.to_string().contains("boom"));
    }
}
