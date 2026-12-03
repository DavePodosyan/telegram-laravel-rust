use frankenstein::types::Message;

/// What kind of media a [`FileRef`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Photo,
    Document,
    Video,
    Audio,
    Voice,
    VideoNote,
    Animation,
    Sticker,
}

/// A file attached to a message, ready for [`Context::download`](crate::Context::download).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRef {
    pub id: String,
    pub unique_id: String,
    pub size: Option<u64>,
    pub kind: FileKind,
}

impl FileRef {
    fn new(kind: FileKind, id: &str, unique_id: &str, size: Option<u64>) -> Self {
        Self {
            id: id.to_owned(),
            unique_id: unique_id.to_owned(),
            size,
            kind,
        }
    }

    /// The file `message` carries; a photo's largest size.
    pub(crate) fn of(message: &Message) -> Option<Self> {
        let photo = message.photo.as_ref().and_then(|sizes| sizes.last());

        if let Some(photo) = photo {
            return Some(Self::new(
                FileKind::Photo,
                &photo.file_id,
                &photo.file_unique_id,
                photo.file_size,
            ));
        }
        if let Some(file) = &message.document {
            return Some(Self::new(
                FileKind::Document,
                &file.file_id,
                &file.file_unique_id,
                file.file_size,
            ));
        }
        if let Some(file) = &message.video {
            return Some(Self::new(
                FileKind::Video,
                &file.file_id,
                &file.file_unique_id,
                file.file_size,
            ));
        }
        if let Some(file) = &message.audio {
            return Some(Self::new(
                FileKind::Audio,
                &file.file_id,
                &file.file_unique_id,
                file.file_size,
            ));
        }
        if let Some(file) = &message.voice {
            return Some(Self::new(
                FileKind::Voice,
                &file.file_id,
                &file.file_unique_id,
                file.file_size,
            ));
        }
        if let Some(file) = &message.video_note {
            return Some(Self::new(
                FileKind::VideoNote,
                &file.file_id,
                &file.file_unique_id,
                file.file_size,
            ));
        }
        if let Some(file) = &message.animation {
            return Some(Self::new(
                FileKind::Animation,
                &file.file_id,
                &file.file_unique_id,
                file.file_size,
            ));
        }

        message
            .sticker
            .as_ref()
            .map(|file| Self::new(FileKind::Sticker, &file.file_id, &file.file_unique_id, file.file_size))
    }
}
