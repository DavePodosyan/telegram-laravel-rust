use std::collections::HashMap;
use std::time::Duration;

use frankenstein::AsyncTelegramApi;
use frankenstein::methods::{DeleteWebhookParams, GetUpdatesParams};
use frankenstein::response::MethodResponse;
use frankenstein::types::AllowedUpdate;
use frankenstein::updates::Update;
use futures_util::future::join_all;
use laravel::console::{Console, Shutdown, Signal};
use laravel::task;
use serde_json::Value;
use tokio::sync::watch;

use crate::client::{describe, mask_token};
use crate::config::env_prefix;
use crate::conversation::{ConversationKey, is_busy};
use crate::pipeline::{self, Outcome};
use crate::router::Bot;
use crate::{Client, Context};

/// How long one `getUpdates` waits for updates, in seconds.
const LONG_POLL: u32 = 30;

/// The longest wait between retries.
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// How `telegram:run` polls.
pub(crate) struct Options {
    pub delete_webhook: bool,
    pub allowed_updates: Option<Vec<AllowedUpdate>>,
    pub once: bool,
}

/// The stop requests a poller watches: the first Ctrl+C or `SIGTERM` finishes the batch in
/// progress, and a second one abandons it.
pub(crate) struct Stop {
    shutdown: Shutdown,
    abandon: watch::Receiver<bool>,
}

impl Stop {
    pub(crate) fn trap(console: &Console) -> std::io::Result<Self> {
        let shutdown = console.trap_shutdown()?;
        let (abandon_tx, abandon) = watch::channel(false);
        let mut received = 0;

        console.trap(stop_signals(), move |_| {
            received += 1;

            if received > 1 {
                abandon_tx.send_replace(true);
            }
        })?;

        Ok(Self { shutdown, abandon })
    }

    async fn abandoned(&self) {
        let _ = self.abandon.clone().wait_for(|abandon| *abandon).await;
    }

    /// Waits for the next stop request: the first, or the second when the first already came.
    async fn next(&self) {
        if self.shutdown.is_requested() {
            self.abandoned().await;
        } else {
            self.shutdown.wait().await;
        }
    }
}

fn stop_signals() -> Vec<Signal> {
    #[cfg(unix)]
    return vec![Signal::Interrupt, Signal::Terminate];

    #[cfg(not(unix))]
    vec![Signal::Interrupt]
}

/// Polls one bot until stopped, handling each batch of updates before confirming it. Returns the
/// exit status.
pub(crate) async fn run(console: &mut Console, routes: &Bot, client: &Client, options: Options, stop: Stop) -> u8 {
    match poll(console, routes, client, &options, &stop).await {
        Ok(()) => 0,
        Err(message) => {
            console.error(message);

            1
        }
    }
}

async fn poll(
    console: &mut Console,
    routes: &Bot,
    client: &Client,
    options: &Options,
    stop: &Stop,
) -> Result<(), String> {
    let bot = client.bot_name();

    let start = async {
        check_webhook(console, client, options.delete_webhook).await?;

        client.username().await.map_err(|error| error.to_string())
    };
    let username = task::select! {
        started = start => started?,
        () = stop.shutdown.wait() => return Ok(()),
    };
    console.info(format!("Polling @{username} (bot `{bot}`). Press Ctrl+C to stop."));

    let mut offset = None;
    let mut backoff = Backoff::default();

    loop {
        if stop.shutdown.is_requested() {
            break;
        }

        let params = GetUpdatesParams {
            offset,
            limit: None,
            timeout: Some(if options.once { 0 } else { LONG_POLL }),
            allowed_updates: options.allowed_updates.clone(),
        };

        let fetched = task::select! {
            fetched = fetch(client, &params) => fetched,
            () = stop.shutdown.wait() => break,
        };

        let updates = match fetched {
            Ok(updates) => {
                backoff = Backoff::default();
                updates
            }
            Err(error) if options.once || is_fatal(&error) => return Err(explain(bot, &error)),
            Err(error) => {
                let wait = backoff.next();
                tracing::warn!(
                    bot,
                    error = describe(&error),
                    retry_in_seconds = wait.as_secs(),
                    "Telegram's getUpdates failed; retrying"
                );

                task::select! {
                    () = task::sleep(wait) => continue,
                    () = stop.shutdown.wait() => break,
                }
            }
        };

        let Some(last) = updates.iter().map(|(id, _)| *id).max() else {
            if options.once {
                break;
            }

            continue;
        };

        let batch = handle_batch(routes, client, updates);
        let mut batch = std::pin::pin!(batch);
        let mut announced = stop.shutdown.is_requested();

        loop {
            task::select! {
                () = &mut batch => break,
                () = stop.shutdown.wait(), if !announced => {
                    announced = true;
                    console.info("Stopping after the updates in progress. Press Ctrl+C again to stop now.");
                }
                () = stop.abandoned() => {
                    console.warn("Stopped before the updates in progress finished. Telegram will send them again.");

                    return Ok(());
                }
            }
        }

        offset = Some(last + 1);

        if options.once {
            break;
        }

        // Signal traps only run while the command yields, and a batch that's ready at once doesn't.
        tokio::task::yield_now().await;
    }

    if let Some(offset) = offset {
        task::select! {
            () = confirm(client, offset) => {}
            () = stop.next() => {
                console.warn("Stopped before the handled updates were confirmed. Telegram will send them again.");
            }
        }
    }

    Ok(())
}

/// Stops unless the bot has no webhook, or `delete` allows removing it.
async fn check_webhook(console: &mut Console, client: &Client, delete: bool) -> Result<(), String> {
    let bot = client.bot_name();
    let info: MethodResponse<Value> = client
        .request("getWebhookInfo", None::<()>)
        .await
        .map_err(|error| explain(bot, &error))?;
    let url = info.result["url"].as_str().unwrap_or_default();

    if url.is_empty() {
        return Ok(());
    }

    let url = mask_token(url);

    if !delete {
        return Err(format!(
            "The `{bot}` bot has a webhook set to {url}, so Telegram won't hand its updates to telegram:run. Run `laravel telegram:run {bot} --delete-webhook` to remove it and poll, or remove it with `laravel telegram:webhook:remove {bot}`."
        ));
    }

    client
        .delete_webhook(&DeleteWebhookParams::builder().build())
        .await
        .map_err(|error| explain(bot, &error))?;
    console.info(format!(
        "Removed the webhook {url}. Its pending updates are kept and will be polled."
    ));

    Ok(())
}

/// One batch from `getUpdates`: each update's id, and the update unless frankenstein can't read it.
async fn fetch(client: &Client, params: &GetUpdatesParams) -> Result<Vec<(i64, Option<Update>)>, frankenstein::Error> {
    let response: MethodResponse<Vec<Value>> = client.request("getUpdates", Some(params)).await?;

    Ok(response
        .result
        .into_iter()
        .filter_map(|value| {
            let id = value["update_id"].as_i64()?;

            match serde_json::from_value(value) {
                Ok(update) => Some((id, Some(update))),
                Err(error) => {
                    tracing::debug!(
                        bot = client.bot_name(),
                        update_id = id,
                        error = %error,
                        "Ignoring a Telegram update frankenstein couldn't read"
                    );

                    Some((id, None))
                }
            }
        })
        .collect())
}

/// Moves the offset past the handled updates without waiting, so Telegram doesn't send them again.
async fn confirm(client: &Client, offset: i64) {
    let params = GetUpdatesParams {
        offset: Some(offset),
        limit: Some(1),
        timeout: Some(0),
        allowed_updates: None,
    };

    if let Err(error) = fetch(client, &params).await {
        tracing::warn!(
            bot = client.bot_name(),
            error = describe(&error),
            "Couldn't confirm the handled Telegram updates; Telegram will send them again"
        );
    }
}

/// Handles a batch: each person's updates one after another in `update_id` order, different people
/// in parallel.
async fn handle_batch(routes: &Bot, client: &Client, mut updates: Vec<(i64, Option<Update>)>) {
    updates.sort_by_key(|(id, _)| *id);

    let mut groups: Vec<Vec<Update>> = Vec::new();
    let mut people: HashMap<String, usize> = HashMap::new();

    for update in updates.into_iter().filter_map(|(_, update)| update) {
        let ctx = Context::new(client.bot_name().to_owned(), client.clone(), update.clone());

        match ConversationKey::for_update(&ctx).map(|key| key.cache_key()) {
            Some(key) => {
                let index = *people.entry(key).or_insert_with(|| {
                    groups.push(Vec::new());
                    groups.len() - 1
                });

                groups[index].push(update);
            }
            None => groups.push(vec![update]),
        }
    }

    join_all(groups.into_iter().map(|group| async move {
        for update in group {
            handle_update(routes, client, update).await;
        }
    }))
    .await;
}

/// Handles one update as the webhook would, retrying with a backoff while it's busy or the cache
/// store is down, since there is no `503` to make Telegram resend it.
async fn handle_update(routes: &Bot, client: &Client, update: Update) {
    let bot = client.bot_name();
    let update_id = update.update_id;
    let mut backoff = Backoff::default();

    loop {
        let ctx = Context::new(bot.to_owned(), client.clone(), update.clone());

        match pipeline::handle(routes, ctx).await {
            Outcome::Handled => return,
            Outcome::Failed(error) => {
                tracing::error!(bot, update_id, error = %error, "Telegram handler failed");
                laravel::report(error);

                return;
            }
            Outcome::Retry(error) => {
                let wait = backoff.next();

                if is_busy(&error) {
                    tracing::warn!(
                        bot,
                        update_id,
                        retry_in_seconds = wait.as_secs(),
                        "An earlier Telegram update for the same conversation or menu is still being handled; retrying"
                    );
                } else {
                    tracing::warn!(
                        bot,
                        update_id,
                        error = %error,
                        retry_in_seconds = wait.as_secs(),
                        "The cache store failed before the Telegram update was handled; retrying"
                    );
                }

                task::sleep(wait).await;
            }
        }
    }
}

/// Whether polling can't go on: a rejected or malformed token, or another consumer of the bot's
/// updates.
fn is_fatal(error: &frankenstein::Error) -> bool {
    matches!(error, frankenstein::Error::Api(response) if matches!(response.error_code, 401 | 404 | 409))
}

/// Why a call failed, and what to do about it.
fn explain(bot: &str, error: &frankenstein::Error) -> String {
    let description = describe(error);
    let code = match error {
        frankenstein::Error::Api(response) => Some(response.error_code),
        _ => None,
    };

    match code {
        Some(401 | 404) => format!(
            "Telegram rejected the `{bot}` bot's token ({description}). Check {}TOKEN.",
            env_prefix(bot)
        ),
        Some(409) => format!(
            "Telegram stopped polling the `{bot}` bot ({description}). Another telegram:run is polling it, or a webhook was set. Stop the other poller, or remove the webhook with `laravel telegram:webhook:remove {bot}`."
        ),
        _ => format!("Telegram request for the `{bot}` bot failed: {description}"),
    }
}

/// Waits between retries: 1 s, then twice as long each time, up to [`MAX_BACKOFF`].
#[derive(Default)]
struct Backoff(Option<Duration>);

impl Backoff {
    fn next(&mut self) -> Duration {
        let wait = self
            .0
            .map_or(Duration::from_secs(1), |wait| (wait * 2).min(MAX_BACKOFF));
        self.0 = Some(wait);

        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_thirty_seconds() {
        let mut backoff = Backoff::default();
        let waits: Vec<_> = (0..7).map(|_| backoff.next().as_secs()).collect();

        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
    }
}
