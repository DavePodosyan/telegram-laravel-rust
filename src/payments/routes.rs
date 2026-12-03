use std::fmt;
use std::time::Duration;

use frankenstein::methods::AnswerPreCheckoutQueryParams;
use frankenstein::payments::PreCheckoutQuery;
use frankenstein::response::MethodResponse;
use frankenstein::updates::UpdateContent;

use crate::Context;
use crate::conversation::beside;
use crate::errors::into_laravel;
use crate::pipeline::Outcome;
use crate::router::{Bot, Payment};
use crate::webhook::run_guarded;

/// How long a pre-checkout check may run: Telegram allows 10 seconds for the answer.
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);

/// The reason given when a check fails for any reason but [`decline`].
const SOMETHING_WENT_WRONG: &str = "Something went wrong. Please try again.";

/// Declines the payment a pre-checkout route is checking, showing `reason` to the person. A
/// blank `reason` shows "Something went wrong. Please try again." instead, since Telegram needs one.
///
/// ```
/// use telegram_laravel::prelude::*;
/// # #[derive(serde::Serialize, serde::Deserialize)] enum Order { Pro }
/// # impl Payload for Order { const PREFIX: &'static str = "order"; }
/// # fn sold_out(_: &Order) -> bool { true }
///
/// async fn check(ctx: Context) -> laravel::Result<()> {
///     let order: Order = ctx.payload()?;
///
///     if sold_out(&order) {
///         return Err(decline("Sold out, sorry"));
///     }
///
///     Ok(())
/// }
/// ```
pub fn decline(reason: impl Into<String>) -> laravel::Error {
    Decline(reason.into()).into()
}

/// A pre-checkout check refusing the payment on purpose, with the reason to show.
#[derive(Debug)]
struct Decline(String);

impl fmt::Display for Decline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The payment was declined: {}", self.0)
    }
}

impl std::error::Error for Decline {}

/// The update's payment kind and invoice payload, when it is a pre-checkout query or a payment
/// message.
pub(crate) fn invoice_payload(ctx: &Context) -> Option<(Payment, &str)> {
    match &ctx.update().content {
        UpdateContent::PreCheckoutQuery(query) => Some((Payment::PreCheckout, &query.invoice_payload)),
        UpdateContent::Message(message) => {
            if let Some(paid) = &message.successful_payment {
                Some((Payment::Paid, &paid.invoice_payload))
            } else {
                message
                    .refunded_payment
                    .as_ref()
                    .map(|refund| (Payment::Refunded, refund.invoice_payload.as_str()))
            }
        }
        _ => None,
    }
}

/// Hands a pre-checkout query or payment message to the bot's payment routes, or returns `None`
/// for any other update.
pub(crate) async fn handle(bot: &Bot, ctx: &Context) -> Option<Outcome> {
    let (payment, _) = invoice_payload(ctx)?;

    Some(match &ctx.update().content {
        UpdateContent::PreCheckoutQuery(query) => check(bot, ctx, query).await,
        _ => deliver(bot, ctx, payment).await,
    })
}

/// Whether the update is a pre-checkout query, which only the copy handling it may answer.
pub(crate) fn is_pre_checkout(ctx: &Context) -> bool {
    matches!(ctx.update().content, UpdateContent::PreCheckoutQuery(_))
}

/// Runs the pre-checkout route and answers the query once, from its result.
async fn check(bot: &Bot, ctx: &Context, query: &PreCheckoutQuery) -> Outcome {
    let result = match bot.find_payment(ctx) {
        Some(matched) => tokio::time::timeout(
            CHECK_TIMEOUT,
            run_guarded(&matched.middleware, matched.handler, ctx.clone()),
        )
        .await
        .unwrap_or_else(|_| {
            Err(laravel::abort_with(
                500,
                "The pre-checkout check took longer than 8 seconds, so the payment was declined. Telegram allows 10 seconds for the answer; do slow work in the paid route instead.",
            ))
        }),
        None if bot.rejects_payload(&query.invoice_payload) => {
            tracing::warn!(
                bot = ctx.bot_name(),
                payload = query.invoice_payload,
                "A Telegram pre-checkout query's payload has a payment route's prefix but doesn't decode; declining it"
            );

            Err(decline(SOMETHING_WENT_WRONG))
        }
        None => {
            if bot.checks_pre_checkout() {
                tracing::warn!(
                    bot = ctx.bot_name(),
                    payload = query.invoice_payload,
                    "A Telegram pre-checkout query reached no pre-checkout route; approving it"
                );
            }

            Ok(())
        }
    };

    let (reason, failure) = match result {
        Ok(()) => (None, None),
        Err(error) => match error.downcast_ref::<Decline>() {
            // Telegram rejects an empty error_message, so a blank reason gets the generic one.
            Some(Decline(reason)) if !reason.trim().is_empty() => (Some(reason.clone()), None),
            Some(_) => (Some(SOMETHING_WENT_WRONG.to_owned()), None),
            None => (Some(SOMETHING_WENT_WRONG.to_owned()), Some(error)),
        },
    };

    let answered = answer(ctx, query, reason).await;

    match (failure, answered) {
        (Some(error), answered) => {
            if let Err(answer_error) = answered {
                tracing::error!(
                    bot = ctx.bot_name(),
                    error = %answer_error,
                    "Couldn't decline a Telegram pre-checkout query"
                );
            }

            Outcome::Failed(error)
        }
        (None, Err(error)) => Outcome::Failed(error),
        (None, Ok(())) => Outcome::Handled,
    }
}

/// Approves the query, or declines it with `reason`, at once: the answer skips pacing waits and
/// 429 retries, since Telegram cancels the payment after 10 seconds.
async fn answer(ctx: &Context, query: &PreCheckoutQuery, reason: Option<String>) -> laravel::Result<()> {
    let params = AnswerPreCheckoutQueryParams::builder()
        .pre_checkout_query_id(query.id.clone())
        .ok(reason.is_none())
        .maybe_error_message(reason)
        .build();

    ctx.api()
        .request_urgently::<_, MethodResponse<bool>>("answerPreCheckoutQuery", &params)
        .await
        .map(drop)
        .map_err(into_laravel)
}

/// Runs the paid or refunded route for a payment message, under the person's conversation lock,
/// so a conversation it starts or ends is applied.
async fn deliver(bot: &Bot, ctx: &Context, payment: Payment) -> Outcome {
    let Some(matched) = bot.find_payment(ctx) else {
        // A refund is usually one the bot made itself, so a missing `refunded` route is normal; a
        // payment nothing delivers is not.
        if payment == Payment::Refunded {
            tracing::debug!(bot = ctx.bot_name(), "A Telegram refund reached no refunded route");
        } else {
            tracing::warn!(bot = ctx.bot_name(), "A Telegram payment reached no paid route");
        }

        return Outcome::Handled;
    };

    let result = beside(bot, ctx, || {
        run_guarded(&matched.middleware, matched.handler, ctx.clone())
    })
    .await;

    Outcome::from_result(result)
}
