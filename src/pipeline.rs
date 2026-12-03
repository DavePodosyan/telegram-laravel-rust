use std::future::Future;

use crate::Context;
use crate::conversation::{handle_update, is_busy, is_cache_unavailable};
use crate::menu::dispatch::handle_tap;
use crate::pacing::Budget;
use crate::reply::answer_if_needed;
use crate::router::{Bot, addressed_username};

/// How one update ended.
pub(crate) enum Outcome {
    /// A handler took it, or nothing matched.
    Handled,
    /// A handler failed; report it, and don't ask Telegram to resend.
    Failed(laravel::Error),
    /// The update was busy, or the cache store failed before it reached a handler; Telegram should resend it.
    Retry(laravel::Error),
}

impl Outcome {
    fn from_result(result: laravel::Result<()>) -> Self {
        match result {
            Ok(()) => Self::Handled,
            Err(error) if is_busy(&error) || is_cache_unavailable(&error) => Self::Retry(error),
            Err(error) => Self::Failed(error),
        }
    }
}

/// Runs one update through its bot's routes: a menu tap, else the conversation or a route, then the
/// automatic answer for a callback query nothing answered (except when the update must be retried).
pub(crate) async fn handle(routes: &Bot, ctx: Context) -> Outcome {
    within_update(async {
        let username = if addressed_username(&ctx) {
            match ctx.api().username().await {
                Ok(username) => Some(username),
                Err(error) => {
                    tracing::warn!(
                        bot = ctx.bot_name(),
                        error = %error,
                        "Couldn't get the Telegram bot's username; ignoring a command addressed to a bot"
                    );

                    None
                }
            }
        } else {
            None
        };

        let result = match handle_tap(routes, ctx.clone()).await {
            Some(result) => result,
            None => handle_update(routes, ctx.clone(), username.as_deref()).await,
        };
        let outcome = Outcome::from_result(result);

        if !matches!(outcome, Outcome::Retry(_)) {
            answer_if_needed(&ctx).await;
        }

        outcome
    })
    .await
}

/// Runs one update's work with a single wait budget, so its paced waits and 429 retries together
/// stay within the bot's `max_wait` and end 25 s after the update started, keeping a webhook reply
/// inside the route timeout.
pub(crate) async fn within_update<F: Future>(f: F) -> F::Output {
    Budget::scope(f).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::CacheUnavailable;

    #[test]
    fn retry_errors_are_busy_or_cache_unavailable() {
        let cache = CacheUnavailable::from(laravel::abort(500));

        assert!(matches!(
            Outcome::from_result(Err(laravel::Error::from(cache))),
            Outcome::Retry(_)
        ));
        assert!(matches!(
            Outcome::from_result(Err(laravel::abort(500))),
            Outcome::Failed(_)
        ));
        assert!(matches!(Outcome::from_result(Ok(())), Outcome::Handled));
    }
}
