//! Typed button data, written in a compact text format that fits Telegram's 64-byte limit.
//!
//! # Format
//!
//! A value is its type's [`CallbackData::PREFIX`] followed by its fields, each after a `:`, in
//! declaration order:
//!
//! - A struct writes its fields: `Vote { poll: 7, choice: Choice::Yes }` is `vote:7:Yes`.
//! - A unit struct is just the prefix: `refresh`.
//! - An enum writes the variant name, then the variant's fields: `settings:Pick:En`,
//!   `settings:Back`, `settings:Move:1:-2`.
//! - Serde renames are respected: a variant renamed to `y` is written `y`.
//!
//! Fields may be integers, floats, `bool` (`1` or `0`), `char`, strings, enums without data
//! (written as the variant name), and `Option` of those. Nested structs, sequences, maps and
//! enums with data can't be fields; encoding them fails with a hint.
//!
//! Inside a field:
//!
//! - `None` is an empty field: `p:1::3`.
//! - `:` is written `\:` and `\` is written `\\`.
//! - An empty string is written `\0`, so `Some("")` (`\0`) and `None` (empty) stay distinct.
//!   `\0` only ever stands alone; any other escape fails to decode.
//!
//! The whole value must fit in 64 bytes of UTF-8 or encoding fails with a hint giving its size.
//!
//! # Keeping old buttons working
//!
//! Buttons stay in chats after the type changes. Field names are never written, so renaming a
//! field, in Rust or with `#[serde(rename)]`, leaves old buttons working, and so does renaming the
//! type. A new field at the end decodes from old data when it has `#[serde(default)]`; a new
//! `Option` field at the end of a struct or of a variant with named fields decodes as `None`
//! without it.
//!
//! These break old buttons: changing the prefix, renaming a variant, removing or reordering
//! fields, adding a field anywhere else or without a default, and changing a field's type to one
//! that can't read the old text. A broken button usually fails to decode, but reordered fields of
//! the same type decode into each other without an error.
//!
//! # Unsupported serde attributes
//!
//! Fields are matched by position, so attributes that change which fields are written or how
//! they are named on the way in can't be used: `#[serde(alias)]`, `#[serde(skip_serializing)]`,
//! `#[serde(skip_serializing_if)]` and `#[serde(flatten)]`. [`encode`] decodes every value it
//! writes and fails with a hint when it doesn't read back the same, so these show up the first
//! time a button is built (in tests too), not when someone presses it. `#[serde(rename)]`,
//! `#[serde(skip)]` and `#[serde(default)]` work.

mod de;
mod ser;

use std::any::type_name;
use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// A value carried by an inline button and handed back, parsed, when the button is pressed.
///
/// ```
/// use serde::{Deserialize, Serialize};
/// use telegram_laravel::CallbackData;
///
/// #[derive(Serialize, Deserialize)]
/// struct Vote {
///     poll: u32,
///     choice: Choice,
/// }
///
/// #[derive(Serialize, Deserialize)]
/// enum Choice {
///     Yes,
///     No,
/// }
///
/// impl CallbackData for Vote {
///     const PREFIX: &'static str = "vote";
/// }
///
/// let data = telegram_laravel::callback_data::encode(&Vote { poll: 7, choice: Choice::Yes })?;
///
/// assert_eq!(data, "vote:7:Yes");
/// # Ok::<(), laravel::Error>(())
/// ```
///
/// A handler whose second parameter isn't button data doesn't compile:
///
/// ```compile_fail,E0277
/// use telegram_laravel::prelude::*;
///
/// struct Db;
///
/// async fn vote(_: Context, _: Inject<Db>) {}
///
/// fn routes(bot: &mut Bot) {
///     bot.callback_data(vote);
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` isn't typed button data",
    label = "not a `CallbackData` type",
    note = "a `bot.callback_data(..)` handler takes the button's value as its second parameter, right after `Context`; that type derives `Serialize`/`Deserialize` and implements `CallbackData`"
)]
pub trait CallbackData: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Starts every button's data and tells this type's buttons apart from others on the bot.
    /// Keep it short, non-empty and free of `:`.
    const PREFIX: &'static str;
}

/// Writes `value` as button data: its prefix, then its fields separated by `:`.
pub fn encode<T: CallbackData>(value: &T) -> laravel::Result<String> {
    encode_with(&CALLBACK, T::PREFIX, value)
}

/// Reads button data written by [`encode`] back into a `T`.
pub fn decode<T: CallbackData>(data: &str) -> laravel::Result<T> {
    decode_with(&CALLBACK, T::PREFIX, data)
}

/// What differs between the places this format is used: button data and invoice payloads.
///
/// The messages from [`ser`] and [`de`] name the kind as `{noun}`, `{Noun}` and `{look_up}`;
/// [`Kind::fill`] puts the kind's words in.
pub(crate) struct Kind {
    /// What the text is called in messages.
    noun: &'static str,
    /// The noun at the start of a sentence.
    title: &'static str,
    /// Where to keep details that can't be fields.
    look_up: &'static str,
    /// The most bytes Telegram accepts.
    limit: usize,
    /// What to do about a value that doesn't fit.
    over_limit: &'static str,
    /// How to route text with the wrong prefix.
    routing: &'static str,
    /// Why old text stops decoding.
    stale: &'static str,
}

pub(crate) const CALLBACK: Kind = Kind {
    noun: "callback data",
    title: "Callback data",
    look_up: "put an id in the button and look the details up when it's pressed.",
    limit: 64,
    over_limit: "Shorten the prefix and values, or store the details and put their id in the button.",
    routing: "Route it with a `bot.callback_data(..)` route whose handler takes a `{type}`, which only passes data with that prefix.",
    stale: "Buttons made before the type changed stop decoding when a variant is renamed, or a field is removed, reordered or retyped; add new fields at the end with #[serde(default)].",
};

pub(crate) const PAYLOAD: Kind = Kind {
    noun: "invoice payload",
    title: "Invoice payload",
    look_up: "put an id in the payload and look the details up when it comes back.",
    limit: 128,
    over_limit: "Store the details and put their id in the payload.",
    routing: "Route it with a `bot.pre_checkout(..)`, `bot.paid(..)` or `bot.refunded(..)` route whose handler takes a `{type}`, which only pass payloads with that prefix, or read it with ctx.payload::<{type}>().",
    stale: "Invoices sent before the type changed stop decoding when a variant is renamed, or a field is removed, reordered or retyped; add new fields at the end with #[serde(default)].",
};

impl Kind {
    /// Puts this kind's words into a message from [`ser`] or [`de`].
    fn fill(&self, message: &str) -> String {
        message
            .replace("{noun}", self.noun)
            .replace("{Noun}", self.title)
            .replace("{look_up}", self.look_up)
    }

    /// Explains what's wrong with `owner`'s `prefix`, or `None` when it is usable.
    pub(crate) fn invalid_prefix(&self, prefix: &str, owner: &str) -> Option<String> {
        (prefix.is_empty() || prefix.contains(':')).then(|| {
            format!(
                "The {} prefix `{prefix}` of `{owner}` must be non-empty and contain no `:`. Pick a short name such as `vote`.",
                self.noun,
            )
        })
    }
}

pub(crate) fn encode_with<T: Serialize + DeserializeOwned>(
    kind: &Kind,
    prefix: &str,
    value: &T,
) -> laravel::Result<String> {
    check_prefix::<T>(kind, prefix)?;

    let data = write(kind, prefix, value)?;

    let rest = &data[prefix.len()..];
    let read_back = de::from_fields::<T>(rest)
        .map_err(|error| kind.fill(&error.to_string()))
        .and_then(|decoded| match write(kind, prefix, &decoded) {
            Ok(again) if again == data => Ok(()),
            Ok(again) => Err(format!("it reads back as `{again}`")),
            Err(error) => Err(error.to_string()),
        });
    if let Err(error) = read_back {
        return Err(laravel::abort_with(
            500,
            format!(
                "`{}` encodes to `{data}`, which doesn't decode back to the same value: {error}. {}",
                type_name::<T>(),
                kind.fill(ser::POSITIONAL),
            ),
        ));
    }

    if data.len() > kind.limit {
        return Err(laravel::abort_with(
            500,
            format!(
                "`{}` encodes to {} bytes of {}, over Telegram's {}-byte limit. {}",
                type_name::<T>(),
                data.len(),
                kind.noun,
                kind.limit,
                kind.over_limit,
            ),
        ));
    }

    Ok(data)
}

fn write<T: Serialize>(kind: &Kind, prefix: &str, value: &T) -> laravel::Result<String> {
    let fields = ser::to_fields(value).map_err(|error| {
        laravel::abort_with(
            500,
            format!(
                "Can't encode `{}` as {}: {}",
                type_name::<T>(),
                kind.noun,
                kind.fill(&error.to_string()),
            ),
        )
    })?;

    let mut data = prefix.to_owned();
    for field in fields {
        data.push(':');
        data.push_str(&field);
    }

    Ok(data)
}

pub(crate) fn decode_with<T: DeserializeOwned>(kind: &Kind, prefix: &str, data: &str) -> laravel::Result<T> {
    check_prefix::<T>(kind, prefix)?;

    if !matches_prefix(prefix, data) {
        return Err(laravel::abort_with(
            500,
            format!(
                "The {} `{data}` doesn't start with `{prefix}`, the prefix of `{}`. {}",
                kind.noun,
                type_name::<T>(),
                kind.routing.replace("{type}", type_name::<T>()),
            ),
        ));
    }

    de::from_fields(&data[prefix.len()..]).map_err(|error| {
        laravel::abort_with(
            500,
            format!(
                "The {} `{data}` doesn't decode as `{}`: {}. {}",
                kind.noun,
                type_name::<T>(),
                kind.fill(&error.to_string()),
                kind.stale,
            ),
        )
    })
}

/// Whether `data` belongs to the type with `prefix`: it is the prefix itself or starts with `prefix:`.
pub(crate) fn matches_prefix(prefix: &str, data: &str) -> bool {
    data.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

fn check_prefix<T>(kind: &Kind, prefix: &str) -> laravel::Result<()> {
    match kind.invalid_prefix(prefix, type_name::<T>()) {
        Some(problem) => Err(laravel::abort_with(500, problem)),
        None => Ok(()),
    }
}

/// Explains what's wrong with `owner`'s callback data `prefix`, or `None` when it is usable.
pub(crate) fn invalid_prefix(prefix: &str, owner: &str) -> Option<String> {
    CALLBACK.invalid_prefix(prefix, owner)
}

/// Why a value couldn't be written as, or read from, callback data.
#[derive(Debug)]
struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl serde::ser::Error for Error {
    fn custom<M: fmt::Display>(message: M) -> Self {
        Self(message.to_string())
    }
}

impl serde::de::Error for Error {
    fn custom<M: fmt::Display>(message: M) -> Self {
        Self(message.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::matches_prefix;

    #[test]
    fn prefixes_match_whole_segments() {
        assert!(matches_prefix("vote", "vote"));
        assert!(matches_prefix("vote", "vote:7"));
        assert!(!matches_prefix("vote", "votes:7"));
        assert!(!matches_prefix("vote", "vot"));
        assert!(!matches_prefix("vote", ""));
    }
}
