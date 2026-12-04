use std::future::Future;

use crate::Context;
use crate::conversation::{handle_update, is_busy, is_cache_unavailable};
use crate::dedupe::{self, Claim, InFlight};
use crate::inline;
use crate::membership;
use crate::menu::dispatch::handle_tap;
use crate::pacing::Budget;
use crate::payments::routes::{self as payments, is_pre_checkout};
use crate::reply::answer_if_needed;
use crate::router::{Bot, addressed_username};

/// How one update ended.
pub(crate) enum Outcome {
    /// A handler took it, or nothing matched.
    Handled,
    /// A handler failed; report it, and don't ask Telegram to resend.
    Failed(laravel::Error),
    /// The update was busy, another copy of it is still being handled, or the cache store failed
    /// before it reached a handler; Telegram should resend it.
    Retry(laravel::Error),
}

impl Outcome {
    pub(crate) fn from_result(result: laravel::Result<()>) -> Self {
        match result {
            Ok(()) => Self::Handled,
            Err(error) if is_busy(&error) || is_cache_unavailable(&error) => Self::Retry(error),
            Err(error) => Self::Failed(error),
        }
    }
}

/// Runs one update through its bot's routes, unless a copy of it was already handled or is still
/// being handled.
pub(crate) async fn handle(routes: &Bot, ctx: Context) -> Outcome {
    if !ctx.api().dedupe {
        return route(routes, ctx).await;
    }

    let bot = ctx.bot_name().to_owned();
    let update_id = i64::from(ctx.update().update_id);

    match dedupe::claim(&bot, update_id).await {
        Claim::Duplicate => {
            tracing::debug!(bot, update_id, "Skipping a Telegram update already handled");

            Outcome::Handled
        }
        // The running copy answers the query, and Telegram won't wait for a resend.
        Claim::InFlight if is_pre_checkout(&ctx) => Outcome::Handled,
        Claim::InFlight => Outcome::Retry(InFlight.into()),
        Claim::Fresh => {
            let outcome = route(routes, ctx).await;
            dedupe::finish(&bot, update_id, &outcome).await;

            outcome
        }
        Claim::Unchecked => route(routes, ctx).await,
    }
}

/// Routes one update: a pre-checkout query or payment to the payment routes only, a `my_chat_member`
/// update, inline query or chosen inline result to its own routes only when the bot has any, else a menu
/// tap, else the conversation or a route, then the automatic answer for a callback query nothing
/// answered (except when the update must be retried).
async fn route(routes: &Bot, ctx: Context) -> Outcome {
    within_update(async {
        if let Some(outcome) = payments::handle(routes, &ctx).await {
            return outcome;
        }

        if let Some(outcome) = membership::handle(routes, &ctx).await {
            return outcome;
        }

        if let Some(outcome) = inline::handle(routes, &ctx).await {
            return outcome;
        }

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

    #[test]
    fn an_in_flight_copy_is_busy() {
        assert!(is_busy(&InFlight.into()));
    }
}
