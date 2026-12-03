use laravel::config::Section;

#[derive(Clone, Section)]
pub struct TelegramConfig {
    /// The bot token from @BotFather.
    #[env("TELEGRAM_TOKEN")]
    pub token: Option<String>,

    /// The secret Telegram sends back in every webhook request.
    #[env("TELEGRAM_WEBHOOK_SECRET")]
    pub webhook_secret: Option<String>,
}

impl TelegramConfig {
    pub fn token(&self) -> Option<&str> {
        non_empty(&self.token)
    }

    pub fn webhook_secret(&self) -> Option<&str> {
        non_empty(&self.webhook_secret)
    }
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}
