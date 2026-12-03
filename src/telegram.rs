use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use crate::client::{Client, HttpTransport, Transport, UnavailableTransport};
use crate::config::{BotConfig, TelegramConfig, env_prefix};
use crate::pacing::{PacedTransport, Sleep};
use crate::testing::fake::FakeState;

/// Sends Telegram requests from anywhere in the application.
///
/// It dereferences to the `default` bot's [`Client`]. Reach another bot with
/// [`bot`](Telegram::bot).
pub struct Telegram {
    clients: HashMap<String, Client>,
    names: Vec<String>,
    default: Client,
    pub(crate) fake: Option<Arc<FakeState>>,
}

impl Telegram {
    pub(crate) fn from_config(config: &TelegramConfig) -> Self {
        Self::assemble(config, None, |bot| {
            let transport: Arc<dyn Transport> = match bot.token() {
                Some(token) if bot.pacing => Arc::new(PacedTransport::new(
                    Arc::new(HttpTransport::new(token)),
                    bot.max_wait,
                    Arc::new(Sleep),
                )),
                Some(token) => Arc::new(HttpTransport::new(token)),
                None => Arc::new(UnavailableTransport::new(format!(
                    "Set {}TOKEN to use the `{}` Telegram bot.",
                    env_prefix(&bot.name),
                    bot.name,
                ))),
            };

            let mut client = Client::new(&bot.name, transport, bot.username().map(str::to_owned), None);
            client.paced = bot.pacing && bot.token().is_some();

            client
        })
    }

    /// Builds the service around one client per registered bot, made by `client`.
    pub(crate) fn assemble(
        config: &TelegramConfig,
        fake: Option<Arc<FakeState>>,
        client: impl Fn(&BotConfig) -> Client,
    ) -> Self {
        let clients: HashMap<_, _> = config.bots.iter().map(|bot| (bot.name.clone(), client(bot))).collect();
        let names: Vec<_> = config.bots.iter().map(|bot| bot.name.clone()).collect();

        let default = clients.get("default").cloned().unwrap_or_else(|| {
            unavailable(
                "default",
                &format!(
                    "No Telegram bot named `default` is registered. Registered bots: {}. Register a `default` bot, or reach another with telegram.bot(name).",
                    registered(&names),
                ),
                &fake,
            )
        });

        Self {
            clients,
            names,
            default,
            fake,
        }
    }

    /// The named bot's client. An unknown name fails when the client is used.
    pub fn bot(&self, name: &str) -> Client {
        self.clients.get(name).cloned().unwrap_or_else(|| {
            unavailable(
                name,
                &format!(
                    "No Telegram bot named `{name}` is registered. Registered bots: {}.",
                    registered(&self.names),
                ),
                &self.fake,
            )
        })
    }

    pub(crate) fn is_fake(&self) -> bool {
        self.fake.is_some()
    }
}

impl Deref for Telegram {
    type Target = Client;

    fn deref(&self) -> &Client {
        &self.default
    }
}

/// A client for an unregistered bot: requests fail, and fake assertions panic, with `description`.
fn unavailable(bot: &str, description: &str, fake: &Option<Arc<FakeState>>) -> Client {
    let transport = Arc::new(UnavailableTransport::new(description.to_owned()));
    let mut client = Client::new(bot, transport, None, fake.clone());
    client.unregistered = Some(description.to_owned());

    client
}

fn registered(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}
