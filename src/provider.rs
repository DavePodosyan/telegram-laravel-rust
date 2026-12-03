use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use laravel::config::{Config, Env};
use laravel::container::Container;
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::{BotConfig, TelegramConfig, env_prefix};
use crate::router::Bot;
use crate::router::RoutesFn;
use crate::telegram::Telegram;
use crate::webhook::{Routers, webhook};

const TESTING_WEBHOOK_SECRET: &str = "telegram-laravel-testing-secret";
const DEFAULT_MAX_WAIT: u64 = 10;

/// Registers the application's Telegram bots.
#[derive(Default)]
pub struct TelegramServiceProvider {
    bots: Vec<(String, RoutesFn)>,
}

impl TelegramServiceProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the `default` bot.
    pub fn routes(routes: RoutesFn) -> Self {
        Self::new().bot("default", routes)
    }

    pub fn bot(mut self, name: &str, routes: RoutesFn) -> Self {
        self.bots.push((name.to_owned(), routes));
        self
    }
}

impl ServiceProvider for TelegramServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let testing = env.get::<String>("APP_ENV").as_deref() == Some("testing");

        let bots = self
            .bots
            .iter()
            .map(|(name, _)| {
                let prefix = env_prefix(name);
                let read = |key: &str| {
                    env.get::<String>(&format!("{prefix}{key}"))
                        .filter(|value| !value.is_empty())
                };

                BotConfig {
                    name: name.clone(),
                    token: read("TOKEN"),
                    webhook_secret: read("WEBHOOK_SECRET")
                        .or_else(|| testing.then(|| TESTING_WEBHOOK_SECRET.to_owned())),
                    username: read("USERNAME")
                        .map(|username| username.strip_prefix('@').unwrap_or(&username).to_owned())
                        .filter(|username| !username.is_empty()),
                    pacing: env.get::<bool>(&format!("{prefix}PACING")).unwrap_or(true),
                    max_wait: Duration::from_secs(
                        env.get::<u64>(&format!("{prefix}MAX_WAIT")).unwrap_or(DEFAULT_MAX_WAIT),
                    ),
                    dedupe: env.get::<bool>(&format!("{prefix}DEDUPE")).unwrap_or(true),
                }
            })
            .collect();

        config.set(TelegramConfig { bots });
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| Ok(Telegram::from_config(app.config().section::<TelegramConfig>())));

        let routers = self
            .bots
            .iter()
            .map(|(name, routes)| {
                let mut bot = Bot::new();
                routes(&mut bot);

                (name.clone(), Arc::new(bot))
            })
            .collect::<HashMap<_, _>>();

        app.instance(Routers(routers));
        app.discover(env!("CARGO_CRATE_NAME"));
        app.routing().api(|route| {
            route.post("/telegram/{bot}/webhook", webhook);
        });
    }

    async fn boot(&self, _app: &Container) -> laravel::Result<()> {
        for (index, (name, _)) in self.bots.iter().enumerate() {
            if !is_valid_name(name) {
                return Err(laravel::abort_with(
                    500,
                    format!("Telegram bot name `{name}` must use lowercase letters, digits and `_`."),
                ));
            }

            if self.bots[..index].iter().any(|(other, _)| other == name) {
                return Err(laravel::abort_with(
                    500,
                    format!("Telegram bot `{name}` is registered twice."),
                ));
            }
        }

        Ok(())
    }
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}
