use std::fmt;
use std::time::Duration;

use laravel::cache;

use crate::pipeline::Outcome;

/// Longer than an update's 25 s deadline, so a copy still being handled keeps its claim, and
/// short enough that Telegram's resend after a crash is handled.
const RUNNING_TTL: Duration = Duration::from_secs(60);

/// As long as Telegram keeps an undelivered update.
const DONE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

const RUNNING: &str = "running";
const DONE: &str = "done";

/// What the cache says about an update about to be handled.
pub(crate) enum Claim {
    /// No copy was seen: this one is handled, and [`finish`] records how it ended.
    Fresh,
    /// A copy was already handled.
    Duplicate,
    /// Another copy is still being handled.
    InFlight,
    /// The cache store failed, so the update is handled unchecked.
    Unchecked,
}

/// Claims `update_id` for this copy of the update.
pub(crate) async fn claim(bot: &str, update_id: i64) -> Claim {
    let key = key(bot, update_id);

    let result = async {
        if cache::add(&key, RUNNING, RUNNING_TTL).await? {
            return Ok(Claim::Fresh);
        }

        Ok::<_, laravel::Error>(match cache::get::<String>(&key).await?.as_deref() {
            Some(DONE) => Claim::Duplicate,
            _ => Claim::InFlight,
        })
    }
    .await;

    result.unwrap_or_else(|error| {
        tracing::warn!(
            bot,
            update_id,
            error = %error,
            "The cache store failed checking for a duplicate Telegram update; handling it anyway"
        );

        Claim::Unchecked
    })
}

/// Records how a claimed update ended: handled or failed for good, or released so Telegram's
/// resend is handled.
pub(crate) async fn finish(bot: &str, update_id: i64, outcome: &Outcome) {
    let key = key(bot, update_id);

    let result = match outcome {
        Outcome::Handled | Outcome::Failed(_) => cache::put(&key, DONE, DONE_TTL).await,
        Outcome::Retry(_) => cache::forget(&key).await.map(|_| ()),
    };

    if let Err(error) = result {
        tracing::warn!(
            bot,
            update_id,
            error = %error,
            "The cache store failed recording how a Telegram update ended; a copy of it may be handled again"
        );
    }
}

fn key(bot: &str, update_id: i64) -> String {
    format!("telegram:{bot}:update:{update_id}")
}

/// Another copy of the update holds its claim, so this one must wait for Telegram's resend.
#[derive(Debug)]
pub(crate) struct InFlight;

impl fmt::Display for InFlight {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Another copy of this Telegram update is still being handled.")
    }
}

impl std::error::Error for InFlight {}
