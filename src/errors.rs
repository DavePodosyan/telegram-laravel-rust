use std::error::Error as StdError;
use std::fmt;
use std::time::Duration;

use frankenstein::response::ErrorResponse;

use crate::client::describe;

/// What a failed Bot API call says about the chat, for deciding what to do next.
///
/// Implemented for frankenstein's [`Error`](frankenstein::Error), for [`ApiError`] and for
/// `laravel::Error`, so the checks work on direct calls, on `ctx.reply(..)` and after `?`. For an
/// error that isn't Telegram refusing a call — a network failure, a missing token, a handler's own
/// error — every check is `false` and every value `None`.
///
/// ```no_run
/// # use telegram_laravel::prelude::*;
/// # async fn handle(ctx: Context) -> laravel::Result<()> {
/// match ctx.reply("Your order shipped").await {
///     Ok(_) => {}
///     Err(error) if error.is_unreachable() => { /* stop messaging this chat */ }
///     Err(error) => return Err(error),
/// }
/// # Ok(()) }
/// ```
pub trait TelegramError {
    /// Telegram's `error_code`, when Telegram refused the call.
    fn telegram_code(&self) -> Option<u16>;

    /// Telegram's `description`, such as `Forbidden: bot was blocked by the user`.
    fn telegram_description(&self) -> Option<&str>;

    /// How long Telegram asked to wait before trying again, from `parameters.retry_after`.
    fn retry_after(&self) -> Option<Duration>;

    /// The user blocked the bot (403).
    fn is_blocked(&self) -> bool;

    /// The user deleted their account (403).
    fn is_deactivated(&self) -> bool;

    /// The bot was removed from the group or channel (403).
    fn is_kicked(&self) -> bool;

    /// The chat doesn't exist, or the bot never talked to it (400).
    fn is_chat_not_found(&self) -> bool;

    /// The bot can't message this chat any more: any 403, or chat not found.
    fn is_unreachable(&self) -> bool;

    /// An edit that changes nothing (400).
    fn is_not_modified(&self) -> bool;

    /// The message was deleted, or can no longer be edited or deleted (400).
    fn is_message_gone(&self) -> bool;

    /// Telegram's flood limit refused the call (429); see [`retry_after`](Self::retry_after).
    fn is_rate_limited(&self) -> bool;
}

const MESSAGE_GONE: &[&str] = &[
    "message to edit not found",
    "message to delete not found",
    "message can't be edited",
    "message can't be deleted",
];

/// Telegram's refusal, if this is one. The package's own errors use code 0, so they aren't.
fn refusal(error: &frankenstein::Error) -> Option<&ErrorResponse> {
    match error {
        frankenstein::Error::Api(response) if response.error_code != 0 => Some(response),
        _ => None,
    }
}

/// Whether Telegram refused with `code` and a description containing any of `phrases`.
fn says(error: &frankenstein::Error, code: u64, phrases: &[&str]) -> bool {
    refusal(error).is_some_and(|response| {
        let description = response.description.to_lowercase();

        response.error_code == code && phrases.iter().any(|phrase| description.contains(phrase))
    })
}

impl TelegramError for frankenstein::Error {
    fn telegram_code(&self) -> Option<u16> {
        refusal(self).and_then(|response| u16::try_from(response.error_code).ok())
    }

    fn telegram_description(&self) -> Option<&str> {
        refusal(self).map(|response| response.description.as_str())
    }

    fn retry_after(&self) -> Option<Duration> {
        refusal(self)?
            .parameters?
            .retry_after
            .map(|seconds| Duration::from_secs(seconds.into()))
    }

    fn is_blocked(&self) -> bool {
        says(self, 403, &["bot was blocked by the user"])
    }

    fn is_deactivated(&self) -> bool {
        says(self, 403, &["user is deactivated"])
    }

    fn is_kicked(&self) -> bool {
        says(self, 403, &["bot was kicked"])
    }

    fn is_chat_not_found(&self) -> bool {
        says(self, 400, &["chat not found"])
    }

    fn is_unreachable(&self) -> bool {
        self.telegram_code() == Some(403) || self.is_chat_not_found()
    }

    fn is_not_modified(&self) -> bool {
        says(self, 400, &["message is not modified"])
    }

    fn is_message_gone(&self) -> bool {
        says(self, 400, MESSAGE_GONE)
    }

    fn is_rate_limited(&self) -> bool {
        self.telegram_code() == Some(429)
    }
}

/// A failed Bot API call, as the package's helpers return it inside `laravel::Error`.
///
/// Its message is Telegram's description, such as `Forbidden: bot was blocked by the user`, and
/// its [`source`](StdError::source) is frankenstein's error. Wrap a direct call's error in it for
/// the same clean message: `telegram.send_message(&params).await.map_err(ApiError::from)?`.
#[derive(Debug)]
pub struct ApiError(frankenstein::Error);

impl ApiError {
    /// Frankenstein's error, for everything the checks don't cover.
    pub fn inner(&self) -> &frankenstein::Error {
        &self.0
    }
}

impl From<frankenstein::Error> for ApiError {
    fn from(error: frankenstein::Error) -> Self {
        Self(error)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&describe(&self.0))
    }
}

impl StdError for ApiError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.0)
    }
}

/// The Telegram error inside a `laravel::Error`, wrapped or not.
fn telegram(error: &laravel::Error) -> Option<&frankenstein::Error> {
    error
        .downcast_ref::<ApiError>()
        .map(ApiError::inner)
        .or_else(|| error.downcast_ref::<frankenstein::Error>())
}

macro_rules! forward_checks {
    ($type:ty, $inner:expr) => {
        impl TelegramError for $type {
            fn telegram_code(&self) -> Option<u16> {
                $inner(self).and_then(TelegramError::telegram_code)
            }

            fn telegram_description(&self) -> Option<&str> {
                $inner(self).and_then(TelegramError::telegram_description)
            }

            fn retry_after(&self) -> Option<Duration> {
                $inner(self).and_then(TelegramError::retry_after)
            }

            fn is_blocked(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_blocked)
            }

            fn is_deactivated(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_deactivated)
            }

            fn is_kicked(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_kicked)
            }

            fn is_chat_not_found(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_chat_not_found)
            }

            fn is_unreachable(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_unreachable)
            }

            fn is_not_modified(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_not_modified)
            }

            fn is_message_gone(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_message_gone)
            }

            fn is_rate_limited(&self) -> bool {
                $inner(self).is_some_and(TelegramError::is_rate_limited)
            }
        }
    };
}

fn wrapped(error: &ApiError) -> Option<&frankenstein::Error> {
    Some(&error.0)
}

forward_checks!(ApiError, wrapped);
forward_checks!(laravel::Error, telegram);

/// `error` as a `laravel::Error`: a 500 whose message is Telegram's description, still checkable
/// with [`TelegramError`].
pub(crate) fn into_laravel(error: frankenstein::Error) -> laravel::Error {
    laravel::Error::from(ApiError(error))
}
