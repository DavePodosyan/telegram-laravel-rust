# Running a bot

Telegram hands a bot its updates in one of two ways: it posts them to the application's [webhook](installation.md#webhook), or the bot asks for them with `laravel telegram:run`. Both run each update through the same routes, middleware, conversations and menus. This page covers both, the console commands that set them up, and how calls to Telegram are paced to its flood limits.

## Polling or a webhook

Polling is fine in production for a bot that runs on one server. It needs no public https address. Run `telegram:run` under systemd or Supervisor, the way you run a queue worker. Switch to the webhook when the bot scales out across several servers: any server behind the URL can take an update, while only one process can poll.

Polling's trade-offs:

- **One poller per bot.** Telegram hands a bot's updates to a single `getUpdates` caller. When two `telegram:run` processes poll the same bot, Telegram ends one of them with a `409`.
- **A stuck update pauses the bot.** The poller confirms a batch only after it has handled every update in it, so an update that keeps waiting holds up the next batch. See [what a batch does](#batches).
- **The connection is always open.** Each `getUpdates` waits up to 30 seconds for updates, then the poller asks again.

A bot uses one or the other. Telegram won't answer `getUpdates` while a webhook is set, so `telegram:run` refuses to start until the webhook is removed.

## Polling with `telegram:run`

```shell
laravel telegram:run
laravel telegram:run admin --delete-webhook
```

| Argument or flag | Effect |
| --- | --- |
| `bot` | The bot to poll. `default` unless given. |
| `--delete-webhook` | Removes the bot's webhook first, keeping the updates Telegram is holding for it, so they're polled. |
| `--allowed-updates=message,callback_query` | Asks only for these update types, using the Bot API's `allowed_updates` names. Without it, Telegram uses the list it was last given. |
| `--once` | Handles one batch of pending updates without waiting for more, confirms it, and exits. |

On start, the command prints the bot's `@username` and how to stop. When the bot has a webhook, it stops instead, prints the webhook's URL, and suggests `--delete-webhook` or `telegram:webhook:remove`. Anything shaped like a bot token in a printed URL is shown as `<token>`.

### Batches

Each `getUpdates` returns a batch of updates. The poller handles the whole batch, then confirms it, so Telegram doesn't send it again:

- Updates from the same person in the same chat, and the same forum topic, are handled one after another, in the order Telegram sent them. Different people's updates are handled in parallel. Other updates, such as edited messages or channel posts, are each handled on their own.
- An update that is [busy](conversations.md#one-update-at-a-time), because an earlier update still holds the lock of the same conversation or menu, or that can't reach the cache store, is retried after 1 second, then 2, then 4, doubling up to 30 seconds, until it goes through. On the webhook, a `503` makes Telegram resend it. Here the poller waits instead, and the rest of the batch waits with it.
- A handler that fails is logged at error level and passed to `laravel::report`, as on the webhook. It isn't retried.

When `getUpdates` itself fails, the poller logs a warning and retries with the same backoff. These errors stop the command with exit code `1` and an explanation:

- `401` or `404`: Telegram rejected the token, or it isn't a token at all. Check `TELEGRAM_TOKEN` (`TELEGRAM_ADMIN_TOKEN` for `admin`).
- `409`: another `telegram:run` is polling the bot, or a webhook was set while it polled. If the `409` comes right after a batch was handled, that batch wasn't confirmed, so the webhook or the other poller may receive it again.

### Stopping

Press Ctrl+C, or send `SIGTERM` on Unix, to stop. The poller finishes the batch in progress, confirms it, and exits with `0`. A second Ctrl+C stops at once: the batch isn't confirmed, so Telegram sends all of it again on the next start, including updates that were already handled. Ctrl+C also stops a start that hangs, such as a slow `getWebhookInfo`, and a final confirmation that hangs, in which case Telegram sends the batch again.

### `--once`

`telegram:run --once` asks for the pending updates without waiting, handles and confirms the batch Telegram returns, up to 100 updates, and exits. A failing `getUpdates` stops it with exit code `1` instead of retrying. It suits a test, or a one-off catch-up after downtime. See [testing](testing.md#polling).

### In production

Run the poller under a process manager so it starts with the machine and restarts if it exits:

```ini
# /etc/systemd/system/app-telegram.service
[Unit]
Description=Telegram bot
After=network.target

[Service]
WorkingDirectory=/srv/app
ExecStart=/srv/app/app telegram:run
Restart=always
KillSignal=SIGTERM
TimeoutStopSec=60

[Install]
WantedBy=multi-user.target
```

Give the stop timeout enough time for a batch to finish. A poller killed mid-batch leaves the batch unconfirmed, and Telegram sends it again. Restart the service on every deploy, as you would a queue worker.

## Setting the webhook

```shell
laravel telegram:webhook:set
laravel telegram:webhook:info
laravel telegram:webhook:remove
```

`telegram:webhook:set` points Telegram at the bot's [webhook route](installation.md#webhook), `/api/telegram/{bot}/webhook` under `APP_URL`, and passes the bot's webhook secret. It refuses, and says what to set, when the bot has no token, has no webhook secret, or the URL doesn't start with `https://`, since Telegram only delivers to https.

| Flag | Effect |
| --- | --- |
| `bot` | The bot whose webhook to set. `default` unless given. |
| `--url=https://…` | Uses this URL instead of the route under `APP_URL`. |
| `--drop-pending` | Drops the updates Telegram is holding for the bot. |
| `--allowed-updates=message,callback_query` | Asks only for these update types. Without it, Telegram keeps the last list it was given. |
| `--max-connections=N` | The most connections Telegram opens at once to deliver updates, from 1 to 100. |
| `--all` | Sets the webhook of every registered bot, each to its own route. Can't be combined with `--url`. |

`telegram:webhook:info` shows what Telegram knows about the webhook: its URL, the number of pending updates, the last delivery error, the maximum connections, the allowed updates, and whether the bot has a secret configured. A bot without a webhook shows `URL: none (polling)`.

`telegram:webhook:remove` removes the webhook, so the bot can poll. Pending updates are kept unless you pass `--drop-pending`.

Each command takes a bot name, or `--all` for every registered bot. Tokens and webhook secrets never appear in their output.

## The command menu

`telegram:commands:sync` sends the bot's command menu, the list Telegram shows when a person types `/`, from the [descriptions](routing.md#the-command-menu) on its command routes:

```shell
laravel telegram:commands:sync
laravel telegram:commands:sync --dry-run
```

| Flag | Effect |
| --- | --- |
| `bot` | The bot whose menu to sync. `default` unless given. |
| `--dry-run` | Prints the menu without sending it. |
| `--all` | Syncs the menu of every registered bot. |

Before sending, it checks Telegram's rules and says which one the menu breaks: at most 100 commands, names of 1 to 32 lowercase letters, digits and `_`, descriptions of 1 to 256 characters, and each name described on only one route. A bot with no described commands has its menu cleared.

## Pacing

Telegram limits how fast a bot sends, and answers `429 Too Many Requests` past the limit. Every bot's calls wait for these limits before they go out:

| Limit | Applies to |
| --- | --- |
| 30 calls a second | All of the bot's calls that have a `chat_id`, and the answer to a [pre-checkout query](payments.md#checking-before-the-charge), which has none. |
| 3 messages every 3 seconds | Each private chat (a positive `chat_id`). |
| 20 messages a minute | Each group or channel (a negative `chat_id`, or an `@username`). |

Only calls that create messages count toward a chat's limit: the `send*` methods (except `sendChatAction` and drafts such as `sendMessageDraft`, which update a message rather than create one), `copyMessage`, `copyMessages`, `forwardMessage` and `forwardMessages`. Edits, deletes and chat actions count only toward the overall limit, so a reply followed by edits or a menu redraw never waits on the chat. Calls without a `chat_id`, such as `answerCallbackQuery`, aren't paced. The answer to a [pre-checkout query](payments.md#checking-before-the-charge) never waits and isn't retried after a `429`, but counts toward the 30 a second.

The counts live in the application's cache. Use a store every process shares, such as `CACHE_STORE=database` or `redis`, so the web server, queue workers and poller count together. If the cache fails, calls go out unpaced and a warning is logged.

### The wait budget

A paced call waits for its turn, up to the bot's budget: 10 seconds, or `TELEGRAM_MAX_WAIT` in seconds (`TELEGRAM_ADMIN_MAX_WAIT` for `admin`). While handling an update, from the webhook or `telegram:run`, every call the update makes shares one budget, so its waits together stay within the budget. An update's waits also never take it past 25 seconds from its start, counting the time it waited for the person's [lock](conversations.md#one-update-at-a-time) and the handler's own work, so an update that started late gets less than the full budget. Outside an update, in a job, a console command or other code, each call has a budget of its own.

Tasks a handler starts with `laravel::task::spawn` or `tokio::spawn` don't share the update's budget or its deadline. Each call in them gets its own budget.

The webhook route has 30 seconds to answer before Laravel Rust answers `503`, and Telegram sends the update again. The 25-second limit keeps an update's waits inside that, with room for the reply. A `TELEGRAM_MAX_WAIT` of 30 or more lets pacing alone use up those 25 seconds, so the handler's own work can push the request past 30, and a busy update can time out and run twice. Keep it well below 30 for bots on the webhook.

### 429 errors

When a call would wait past what's left of the budget, it doesn't wait. It returns a `429` `Error::Api` whose `parameters.retry_after` is the wait in seconds, rounded up:

```text
Telegram's flood limit for bot `default` needs a 3s wait, but only 1s of the 10s budget is left. Retry later, or call `client.pace(chat)` in queued jobs so they're released instead.
```

When Telegram itself answers `429` with a `retry_after` that fits the remaining budget, the call waits and is sent again, at most 3 times, with a warning logged each time. Otherwise Telegram's error is returned as it came. Match either the same way as any other [error](sending.md#errors):

```rust
use telegram_laravel::prelude::*;

match telegram.send_message(&params).await {
    Ok(_) => {}
    Err(error) if error.is_rate_limited() => {
        tracing::warn!(retry_after = ?error.retry_after(), "Telegram's flood limit refused the message");
    }
    Err(error) => return Err(error.into()),
}
```

### Broadcasting from a job

A job that sends to many chats, or many messages to one, shouldn't sit waiting for the limit, or fail when the budget runs out. Dispatch one job per message, and check the limit before sending with `pace`:

```rust
use laravel::queue::{Queueable, job};
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendMessageParams;
use telegram_laravel::prelude::*;

#[derive(Queueable)]
pub struct SendAnnouncement {
    pub chat_id: i64,
    pub text: String,
}

#[job(retry_for = 1.hours(), max_errors = 3)]
impl SendAnnouncement {
    async fn handle(self, telegram: Inject<Telegram>) -> laravel::Result<()> {
        telegram.pace(self.chat_id).await??;

        let params = SendMessageParams::builder().chat_id(self.chat_id).text(self.text).build();
        telegram.send_message(&params).await?;

        Ok(())
    }
}
```

`pace(chat_id)` checks the bot's overall limit and the chat's message limit without counting a call. When either is full, it returns Laravel Rust's `TooManyAttempts`, and `??` hands it to the queue, which puts the job back until the limit allows it. Use `retry_for` rather than `tries`, since a job may be released many times, and `max_errors` to fail it after a few real errors. `telegram.bot("admin").pace(..)` checks another bot's limits. With pacing off, every chat fits. The outer error is a cache failure, which fails the attempt like any other error.

To keep messages to one chat in order, dispatch them as a chain with `queue::chain`: a released job pauses the chain until it goes through. If one job fails for good, the rest of the chain doesn't run, and failing is the only way a job can stop its chain. The demo's `/burst` command does this. When the person has blocked the bot, its messages return `Ok` rather than fail, so the chain runs on and each later message gets its own quick `403` and is skipped. The command needs a real queue, such as `QUEUE_CONNECTION=database`, and a running worker. On the `sync` connection, each job of a long chain runs inside the one before it, and 40 of them overflow the stack.

### Turning pacing off

Set `TELEGRAM_PACING=false` (`TELEGRAM_ADMIN_PACING=false` for `admin`) to send every call straight away. Telegram's own `429`s are then returned without retrying.

## Duplicate updates

Telegram can deliver an update more than once: it resends an update whose webhook request failed or timed out, and a poller that stops before confirming a batch gets it again. Each bot handles an update once, by its `update_id`, whether it arrives through the webhook or `telegram:run`.

Before an update is routed, its id is claimed in the cache as `running` for 60 seconds. When the update ends:

- Handled, or its handler failed: the id is kept as `done` for 24 hours, as long as Telegram keeps an undelivered update. A copy arriving later is skipped with a `debug` log. A failed handler is reported once, not run again.
- Retried, because the person's conversation or menu was busy or the cache failed before a handler ran: the claim is dropped, so Telegram's resend is handled.

A copy that arrives while the first is still `running` is retried rather than skipped: the webhook answers `503` so Telegram resends it later, and `telegram:run` backs off and tries again, as it does for a busy conversation. If the first copy ends up retried, the resend is handled; if it ends `done`, the resend is skipped. An update is never lost because a copy of it was seen. A pre-checkout query is the exception: a copy that finds the first still `running` is dropped, since the first answers it and Telegram won't wait for a resend.

A handler that is cut off leaves its claim `running` until it expires after 60 seconds: a process that crashes or is killed, or a webhook request stopped by the route's 30-second timeout. Telegram's resends get `503` until the claim expires, and the resend after that runs the handler again. A crash after a handler's side effects but before the update is marked `done` can run the handler again, so make lasting side effects safe to repeat by keying them on an id from the update, such as a payment's `telegram_payment_charge_id`.

The claims live in the application's cache, so every process handling a bot, web servers and pollers alike, must share the store, such as `CACHE_STORE=database` or `redis`. The in-memory `array` store protects one process only. If the cache fails, the update is handled anyway and a warning is logged.

Set `TELEGRAM_DEDUPE=false` (`TELEGRAM_ADMIN_DEDUPE=false` for `admin`) to handle every copy.

## Testing

`app.telegram().text("/start").enqueue()` queues an update for `telegram:run --once`, and `Telegram::fake().paced(&app)` paces the fake as production does. See [testing](testing.md#polling) and [testing pacing](testing.md#pacing).
