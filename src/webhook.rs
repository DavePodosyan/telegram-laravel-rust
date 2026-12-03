use frankenstein::updates::Update;
use laravel::config::Section;
use laravel::prelude::*;

use crate::TelegramConfig;

const SECRET_HEADER: &str = "x-telegram-bot-api-secret-token";

/// `POST /api/telegram/webhook`: receives updates from Telegram.
pub async fn webhook(config: Section<TelegramConfig>, request: Request) -> laravel::Result<StatusCode> {
    let expected = config.webhook_secret().or_abort(403)?;
    let given = request.header(SECRET_HEADER).or_abort(403)?;

    if !secrets_match(given, expected) {
        return Err(laravel::abort(403));
    }

    let body = request.content().or_abort(400)?;
    let update: Update = serde_json::from_slice(body).map_err(|_| laravel::abort(400))?;

    tracing::debug!(update_id = update.update_id, "Telegram update received");

    Ok(StatusCode::OK)
}

fn secrets_match(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}
