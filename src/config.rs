use std::fmt;
use std::time::Duration;

/// The settings of one Telegram bot.
#[derive(Clone)]
pub struct BotConfig {
    pub name: String,
    pub token: Option<String>,
    pub webhook_secret: Option<String>,
    pub username: Option<String>,
    /// Whether calls are paced to Telegram's flood limits. `TELEGRAM_PACING=false` turns it off.
    pub pacing: bool,
    /// The longest a call, or a whole update, waits for pacing and 429 retries. From
    /// `TELEGRAM_MAX_WAIT`, in seconds; 10 by default.
    pub max_wait: Duration,
    /// Whether an update Telegram delivers twice is handled once. `TELEGRAM_DEDUPE=false` turns it off.
    pub dedupe: bool,
}

impl BotConfig {
    pub fn token(&self) -> Option<&str> {
        non_empty(&self.token)
    }

    pub fn webhook_secret(&self) -> Option<&str> {
        non_empty(&self.webhook_secret)
    }

    pub fn username(&self) -> Option<&str> {
        non_empty(&self.username)
    }
}

impl fmt::Debug for BotConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BotConfig")
            .field("name", &self.name)
            .field("token", &self.token().map(|_| "[redacted]"))
            .field("webhook_secret", &self.webhook_secret().map(|_| "[redacted]"))
            .field("username", &self.username)
            .field("pacing", &self.pacing)
            .field("max_wait", &self.max_wait)
            .field("dedupe", &self.dedupe)
            .finish()
    }
}

/// Every registered bot's settings.
#[derive(Clone, Debug)]
pub struct TelegramConfig {
    pub bots: Vec<BotConfig>,
}

impl TelegramConfig {
    pub fn bot(&self, name: &str) -> Option<&BotConfig> {
        self.bots.iter().find(|bot| bot.name == name)
    }
}

/// `TELEGRAM_` for the `default` bot, `TELEGRAM_ADMIN_` for `admin`.
pub(crate) fn env_prefix(name: &str) -> String {
    match name {
        "default" => "TELEGRAM_".to_owned(),
        name => format!("TELEGRAM_{}_", name.to_ascii_uppercase()),
    }
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}
