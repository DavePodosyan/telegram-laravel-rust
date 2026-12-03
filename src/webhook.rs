use std::collections::HashMap;
use std::sync::Arc;

use std::panic::AssertUnwindSafe;

use frankenstein::updates::Update;
use futures_util::FutureExt;
use laravel::prelude::{Inject, IntoResponse, Params, Request, Response, StatusCode};
use serde_json::Value;

use crate::config::TelegramConfig;
use crate::conversation::{handle_update, is_busy, is_cache_unavailable};
use crate::handler::run_chain;
use crate::menu::dispatch::handle_tap;
use crate::reply::answer_if_needed;
use crate::router::{Bot, addressed_username};
use crate::{Context, Telegram};

const SECRET_HEADER: &str = "x-telegram-bot-api-secret-token";
const ERROR_HEADER: &str = "x-telegram-laravel-error";
const ALLOW_ERRORS_HEADER: &str = "x-telegram-laravel-allow-errors";

/// Every bot's routes, built once when the provider registers.
pub(crate) struct Routers(pub HashMap<String, Arc<Bot>>);

/// Receives Telegram's updates for one bot.
///
/// A failing handler still answers `200`, because Telegram resends every update it doesn't get a
/// `2xx` for. Under the fake it answers `500` instead, so tests see the error. An update that
/// waited too long for an earlier update holding its conversation's or menu's lock, or whose
/// conversation or menu the cache store failed to lock or load, answers `503`, so Telegram
/// resends it. A callback query among those isn't answered until Telegram resends it.
///
/// Any other callback query that nothing answered is answered without text, so its button's
/// spinner stops whether a handler took it, failed, or none matched.
pub async fn webhook(
    Params(bot): Params<String>,
    telegram: Inject<Telegram>,
    routers: Inject<Routers>,
    request: Request,
) -> laravel::Result<Response> {
    let routes = routers.0.get(&bot).ok_or_else(|| laravel::abort(404))?;

    verify_secret(&bot, &request)?;

    let (update_id, update) = parse_update(&request)?;

    let update = match update {
        Ok(update) => update,
        Err(error) => {
            tracing::debug!(
                bot,
                update_id,
                error = %error,
                "Ignoring a Telegram update frankenstein couldn't read"
            );

            return ok();
        }
    };

    let client = telegram.bot(&bot);
    let ctx = Context::new(bot.clone(), client.clone(), update);

    let username = if addressed_username(&ctx) {
        match client.username().await {
            Ok(username) => Some(username),
            Err(error) => {
                tracing::warn!(
                    bot,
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

    if !matches!(&result, Err(error) if is_busy(error) || is_cache_unavailable(error)) {
        answer_if_needed(&ctx).await;
    }

    match result {
        Ok(()) => ok(),
        Err(error) if is_busy(&error) => {
            tracing::warn!(
                bot,
                update_id,
                "An earlier Telegram update for the same conversation or menu is still being handled; answering 503 so Telegram resends this one"
            );

            unavailable(&telegram, &error)
        }
        Err(error) if is_cache_unavailable(&error) => {
            tracing::error!(
                bot,
                update_id,
                error = %error,
                "The cache store failed before the Telegram update was handled; answering 503 so Telegram resends it"
            );

            unavailable(&telegram, &error)
        }
        Err(error) if telegram.is_fake() && request.header(ALLOW_ERRORS_HEADER) != Some("1") => {
            Ok(IntoResponse::into_response((
                StatusCode::INTERNAL_SERVER_ERROR,
                [(ERROR_HEADER, "1")],
                error.to_string(),
            )))
        }
        Err(error) => {
            tracing::error!(bot, update_id, error = %error, "Telegram handler failed");
            laravel::report(error);

            ok()
        }
    }
}

/// Runs the chain, turning a panic into an error so it gets the same `200` as any failed handler.
pub(crate) async fn run_guarded(
    middleware: &[crate::handler::ErasedMiddleware],
    handler: crate::handler::ErasedHandler,
    ctx: Context,
) -> laravel::Result<()> {
    match AssertUnwindSafe(run_chain(middleware, handler, ctx))
        .catch_unwind()
        .await
    {
        Ok(result) => result,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic");

            Err(laravel::abort_with(
                500,
                format!("Telegram handler panicked: {message}"),
            ))
        }
    }
}

/// A `503`, so Telegram resends the update. Under the fake it carries the error, so tests see why.
fn unavailable(telegram: &Telegram, error: &laravel::Error) -> laravel::Result<Response> {
    let status = StatusCode::SERVICE_UNAVAILABLE;

    Ok(if telegram.is_fake() {
        IntoResponse::into_response((status, [(ERROR_HEADER, "1")], error.to_string()))
    } else {
        IntoResponse::into_response(status)
    })
}

fn ok() -> laravel::Result<Response> {
    Ok(IntoResponse::into_response(StatusCode::OK))
}

fn verify_secret(bot: &str, request: &Request) -> laravel::Result<()> {
    let config = laravel::config();
    let expected = config
        .section::<TelegramConfig>()
        .bot(bot)
        .and_then(|bot| bot.webhook_secret());

    match (expected, request.header(SECRET_HEADER)) {
        (Some(expected), Some(given)) if same(expected, given) => Ok(()),
        _ => Err(laravel::abort(403)),
    }
}

/// Compares without stopping at the first difference, so timing doesn't reveal the secret.
fn same(expected: &str, given: &str) -> bool {
    let (expected, given) = (expected.as_bytes(), given.as_bytes());
    let differences = expected
        .iter()
        .zip(given)
        .fold(expected.len() ^ given.len(), |acc, (a, b)| acc | usize::from(a ^ b));

    differences == 0
}

/// The `update_id`, and the update itself, or why frankenstein couldn't read it.
fn parse_update(request: &Request) -> laravel::Result<(i64, Result<Update, serde_json::Error>)> {
    let body = request.content().map(|bytes| bytes.as_ref()).unwrap_or_default();
    let value: Value = serde_json::from_slice(body).map_err(|_| laravel::abort(400))?;

    let update_id = value
        .as_object()
        .and_then(|object| object.get("update_id"))
        .and_then(Value::as_i64)
        .ok_or_else(|| laravel::abort(400))?;

    Ok((update_id, serde_json::from_value(value)))
}
