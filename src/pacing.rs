use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use frankenstein::response::{ErrorResponse, ResponseParameters};
use frankenstein::types::ChatId;
use laravel::rate_limit::{self, Limit, TooManyAttempts};
use laravel::time::{Timestamp, ToSpan};
use serde_json::Value;

use crate::client::{Call, Transport};
use crate::config::BotConfig;
use crate::errors::TelegramError;

const OVERALL: Limit = Limit::per_second(30);
const GROUP: Limit = Limit::per_minute(20);
const MAX_RETRIES: u32 = 3;

/// How long after an update starts its waits must end: under the webhook route's 30 s timeout,
/// with room for the reply, however long it waited for the person's lock.
const UPDATE_DEADLINE: Duration = Duration::from_secs(25);

/// How the pacer waits: asleep in production, or by moving the test application's clock in the
/// paced fake.
#[async_trait]
pub(crate) trait Waiter: Send + Sync {
    async fn wait(&self, duration: Duration);
}

pub(crate) struct Sleep;

#[async_trait]
impl Waiter for Sleep {
    async fn wait(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}

tokio::task_local! {
    static BUDGET: Budget;
}

/// The wait spent so far: by one update's calls together, or by one call outside an update.
#[derive(Default)]
pub(crate) struct Budget {
    spent: Mutex<Duration>,
    /// When the update started, on the application's clock.
    started: Option<Timestamp>,
}

impl Budget {
    /// Runs `f` as one update: its paced waits and 429 retries share one budget, and end by
    /// [`UPDATE_DEADLINE`] after it started.
    pub(crate) async fn scope<F: Future>(f: F) -> F::Output {
        let budget = Self {
            spent: Mutex::default(),
            started: clock(),
        };

        BUDGET.scope(budget, f).await
    }

    /// Spends `wait` when it fits within `max_wait` with what's already spent, and before the
    /// update's deadline, or else returns what's left.
    fn spend(&self, wait: Duration, max_wait: Duration) -> Result<(), Duration> {
        let mut spent = self.spent.lock().unwrap();
        let left = max_wait.saturating_sub(*spent).min(self.until_deadline());

        if wait > left {
            return Err(left);
        }

        *spent += wait;
        Ok(())
    }

    fn until_deadline(&self) -> Duration {
        let (Some(started), Some(now)) = (self.started, clock()) else {
            return Duration::MAX;
        };
        let elapsed = Duration::try_from(now.duration_since(started)).unwrap_or(Duration::ZERO);

        UPDATE_DEADLINE.saturating_sub(elapsed)
    }
}

/// The application's time, which tests can freeze and move, when there is an application.
fn clock() -> Option<Timestamp> {
    laravel::context::Context::current().map(|_| laravel::now().timestamp())
}

/// A chat, as Telegram's flood limits see it.
pub(crate) struct Chat {
    id: String,
    group: bool,
}

impl Chat {
    /// The chat in a call's `chat_id`, if it has one.
    fn of(params: &Value) -> Option<Self> {
        match &params["chat_id"] {
            Value::Number(id) => id.as_i64().map(Self::numbered),
            Value::String(id) => Some(Self::named(id)),
            _ => None,
        }
    }

    fn numbered(id: i64) -> Self {
        Self {
            id: id.to_string(),
            group: id < 0,
        }
    }

    /// A chat id given as text: a number, or a channel's `@username`, which is a group.
    fn named(id: &str) -> Self {
        id.parse().map_or_else(
            |_| Self {
                id: id.to_owned(),
                group: true,
            },
            Self::numbered,
        )
    }

    fn limit(&self) -> Limit {
        if self.group { GROUP } else { Limit::per(3, 3.seconds()) }
    }

    fn key(&self, bot: &str) -> String {
        format!("telegram:pace:{bot}:{}", self.id)
    }
}

impl From<ChatId> for Chat {
    fn from(chat: ChatId) -> Self {
        match chat {
            ChatId::Integer(id) => Self::numbered(id),
            ChatId::String(id) => Self::named(&id),
        }
    }
}

fn overall_key(bot: &str) -> String {
    format!("telegram:pace:{bot}")
}

/// Whether a method creates messages, and so counts toward its chat's limit as well as the bot's.
/// Drafts update a message rather than create one.
fn sends(method: &str) -> bool {
    (method.starts_with("send") && method != "sendChatAction" && !method.ends_with("Draft"))
        || matches!(
            method,
            "copyMessage" | "copyMessages" | "forwardMessage" | "forwardMessages"
        )
}

/// Whether a call to `chat` fits the bot's overall limit, and the chat's when it `sends`, without
/// counting it. When both refuse, the longer wait wins.
pub(crate) async fn check(bot: &str, chat: &Chat, sends: bool) -> laravel::Result<Result<(), TooManyAttempts>> {
    let overall = rate_limit::check(&overall_key(bot), OVERALL).await?;
    let per_chat = if sends {
        rate_limit::check(&chat.key(bot), chat.limit()).await?.err()
    } else {
        None
    };

    let refused = overall
        .err()
        .into_iter()
        .chain(per_chat)
        .max_by_key(|refused| *refused.retry_after());

    Ok(refused.map_or(Ok(()), Err))
}

/// Counts a call when both limits allow it. Checking both before counting either means a refusal
/// by one never uses up an attempt of the other.
async fn admit(bot: &str, chat: &Chat, sends: bool) -> laravel::Result<Result<(), TooManyAttempts>> {
    if let Err(refused) = check(bot, chat, sends).await? {
        return Ok(Err(refused));
    }

    rate_limit::hit(&overall_key(bot), OVERALL).await?;
    if sends {
        rate_limit::hit(&chat.key(bot), chat.limit()).await?;
    }

    Ok(Ok(()))
}

/// Counts a call that goes out without waiting: toward the bot's overall limit, and its chat's
/// when it `sends`.
async fn count(bot: &str, chat: Option<&Chat>, sends: bool) -> laravel::Result<()> {
    rate_limit::hit(&overall_key(bot), OVERALL).await?;
    if let Some(chat) = chat.filter(|_| sends) {
        rate_limit::hit(&chat.key(bot), chat.limit()).await?;
    }

    Ok(())
}

/// `inner` paced for `bot`, unless the bot turned pacing off, and whether it is.
pub(crate) fn layer(inner: Arc<dyn Transport>, bot: &BotConfig, waiter: Arc<dyn Waiter>) -> (Arc<dyn Transport>, bool) {
    if !bot.pacing {
        return (inner, false);
    }

    (Arc::new(PacedTransport::new(inner, bot.max_wait, waiter)), true)
}

/// Paces calls to Telegram's flood limits before sending, and retries Telegram's own 429s after.
/// Urgent calls go out at once and aren't retried, but count toward the limits.
pub(crate) struct PacedTransport {
    inner: Arc<dyn Transport>,
    max_wait: Duration,
    waiter: Arc<dyn Waiter>,
}

impl PacedTransport {
    pub(crate) fn new(inner: Arc<dyn Transport>, max_wait: Duration, waiter: Arc<dyn Waiter>) -> Self {
        Self {
            inner,
            max_wait,
            waiter,
        }
    }

    /// Spends `wait` from the update's budget, or else from this call's own.
    fn spend(&self, own: &Budget, wait: Duration) -> Result<(), Duration> {
        BUDGET
            .try_with(|budget| budget.spend(wait, self.max_wait))
            .unwrap_or_else(|_| own.spend(wait, self.max_wait))
    }

    /// Waits until both limits admit the call, or fails with a 429 when that's past the budget.
    /// Without the cache the call goes out unpaced.
    async fn pace(&self, bot: &str, method: &str, chat: &Chat, own: &Budget) -> Result<(), frankenstein::Error> {
        let sends = sends(method);

        loop {
            let refused = match admit(bot, chat, sends).await {
                Ok(Ok(())) => return Ok(()),
                Ok(Err(refused)) => refused,
                Err(error) => {
                    tracing::warn!(
                        bot,
                        method,
                        chat = chat.id,
                        error = %error,
                        "Couldn't pace a Telegram call because the cache failed; sending it unpaced"
                    );

                    return Ok(());
                }
            };

            let wait = *refused.retry_after();
            if let Err(left) = self.spend(own, wait) {
                return Err(over_budget(bot, wait, left, self.max_wait));
            }

            self.waiter.wait(wait).await;
        }
    }
}

#[async_trait]
impl Transport for PacedTransport {
    async fn download(&self, bot: &str, file_path: &str) -> Result<Vec<u8>, frankenstein::Error> {
        self.inner.download(bot, file_path).await
    }

    async fn call(&self, bot: &str, call: Call) -> Result<Value, frankenstein::Error> {
        let own = Budget::default();
        let chat = Chat::of(&call.params);
        let mut retries = 0;

        if call.urgent {
            if let Err(error) = count(bot, chat.as_ref(), sends(&call.method)).await {
                tracing::warn!(
                    bot,
                    method = call.method,
                    error = %error,
                    "Couldn't count an urgent Telegram call because the cache failed; sending it anyway"
                );
            }

            return self.inner.call(bot, call).await;
        }

        loop {
            if let Some(chat) = &chat {
                self.pace(bot, &call.method, chat, &own).await?;
            }

            let error = match self.inner.call(bot, call.clone()).await {
                Ok(response) => return Ok(response),
                Err(error) => error,
            };

            let Some(wait) = error.retry_after().filter(|_| error.is_rate_limited()) else {
                return Err(error);
            };
            if retries == MAX_RETRIES || self.spend(&own, wait).is_err() {
                return Err(error);
            }
            retries += 1;

            tracing::warn!(
                bot,
                method = call.method,
                chat = chat.as_ref().map(|chat| chat.id.as_str()),
                retry_after = wait.as_secs(),
                "Telegram's flood limit refused a call; retrying it"
            );

            self.waiter.wait(wait).await;
        }
    }
}

fn over_budget(bot: &str, wait: Duration, left: Duration, max_wait: Duration) -> frankenstein::Error {
    let seconds = u64::try_from(wait.as_millis().div_ceil(1_000))
        .unwrap_or(u64::MAX)
        .max(1);

    frankenstein::Error::Api(ErrorResponse {
        ok: false,
        description: format!(
            "Telegram's flood limit for bot `{bot}` needs a {seconds}s wait, but only {}s of the {}s budget is left. Retry later, or call `client.pace(chat)` in queued jobs so they're released instead.",
            left.as_secs(),
            max_wait.as_secs(),
        ),
        error_code: 429,
        parameters: Some(ResponseParameters {
            migrate_to_chat_id: None,
            retry_after: Some(u16::try_from(seconds).unwrap_or(u16::MAX)),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_message_creating_calls_count_per_chat() {
        for method in [
            "sendMessage",
            "sendPhoto",
            "sendMediaGroup",
            "copyMessages",
            "forwardMessage",
        ] {
            assert!(sends(method), "{method}");
        }
        for method in [
            "sendChatAction",
            "sendMessageDraft",
            "sendRichMessageDraft",
            "editMessageText",
            "deleteMessage",
            "getChat",
        ] {
            assert!(!sends(method), "{method}");
        }
    }

    #[test]
    fn chats_are_groups_when_negative_or_named() {
        assert!(!Chat::of(&serde_json::json!({"chat_id": 42})).unwrap().group);
        assert!(Chat::of(&serde_json::json!({"chat_id": -100})).unwrap().group);
        assert!(Chat::of(&serde_json::json!({"chat_id": "@news"})).unwrap().group);
        assert!(!Chat::of(&serde_json::json!({"chat_id": "42"})).unwrap().group);
        assert!(Chat::of(&serde_json::json!({"inline_message_id": "x"})).is_none());
    }

    #[test]
    fn budgets_spend_only_what_fits() {
        let budget = Budget::default();
        let max = Duration::from_secs(3);

        assert_eq!(budget.spend(Duration::from_secs(2), max), Ok(()));
        assert_eq!(budget.spend(Duration::from_secs(2), max), Err(Duration::from_secs(1)));
        assert_eq!(budget.spend(Duration::from_secs(1), max), Ok(()));
    }

    #[test]
    fn over_budget_errors_round_the_wait_up() {
        let error = over_budget(
            "default",
            Duration::from_millis(1_200),
            Duration::from_millis(800),
            Duration::from_secs(3),
        );

        let frankenstein::Error::Api(response) = error else {
            panic!("expected an API error");
        };
        assert_eq!(response.error_code, 429);
        assert_eq!(response.parameters.unwrap().retry_after, Some(2));
        assert!(
            response
                .description
                .contains("needs a 2s wait, but only 0s of the 3s budget is left"),
            "{}",
            response.description
        );
    }
}
