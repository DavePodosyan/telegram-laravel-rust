use frankenstein::types::Message;

/// What kind of media a [`FileRef`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A photo; the file is its largest size.
    Photo,
    /// A file sent as a document.
    Document,
    /// A video.
    Video,
    /// A music file.
    Audio,
    /// A voice note.
    Voice,
    /// A round video message.
    VideoNote,
    /// A GIF or silent looping video.
    Animation,
    /// A sticker: a still image, an animated sticker or a video sticker.
    Sticker,
}

/// A file attached to a message, ready for [`Context::download`](crate::Context::download).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRef {
    /// Identifies the file for this bot. Pass it to `download`.
    pub id: String,
    /// Identifies the file across bots and time, so it suits deduplication and file names.
    /// It can't be used to download the file.
    pub unique_id: String,
    /// The file's size in bytes, when Telegram says.
    pub size: Option<u64>,
    /// What kind of media the file came from.
    pub kind: FileKind,
}

impl FileRef {
    /// The file `message` carries; a photo's largest size.
    pub(crate) fn of(message: &Message) -> Option<Self> {
        macro_rules! file {
            ($kind:ident, $media:expr) => {
                $media.map(|media| FileRef {
                    id: media.file_id.clone(),
                    unique_id: media.file_unique_id.clone(),
                    size: media.file_size,
                    kind: FileKind::$kind,
                })
            };
        }

        file!(Photo, message.photo.as_ref().and_then(|sizes| sizes.last()))
            .or_else(|| file!(Document, message.document.as_deref()))
            .or_else(|| file!(Video, message.video.as_deref()))
            .or_else(|| file!(Audio, message.audio.as_deref()))
            .or_else(|| file!(Voice, message.voice.as_deref()))
            .or_else(|| file!(VideoNote, message.video_note.as_deref()))
            .or_else(|| file!(Animation, message.animation.as_deref()))
            .or_else(|| file!(Sticker, message.sticker.as_deref()))
    }
}
