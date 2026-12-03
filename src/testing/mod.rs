pub(crate) mod fake;
mod updates;

pub use fake::SentCall;
pub use updates::{TelegramTestExt, UpdateBuilder};

/// What a feature test needs from this package: `use telegram_laravel::testing::prelude::*;`.
pub mod prelude {
    pub use laravel::testing::prelude::*;
    pub use serde_json::json;

    pub use super::{SentCall, TelegramTestExt};
    pub use crate::Telegram;
}

use crate::{Client, Context};

/// Builds a [`Context`] from update JSON, for this package's own tests.
#[doc(hidden)]
pub fn __test_context(bot: &str, client: Client, update: serde_json::Value) -> Context {
    let update = serde_json::from_value(update).expect("the test update should deserialize");

    Context::new(bot.to_owned(), client, update)
}

/// Every method the fake received, in order, for this package's own tests.
#[doc(hidden)]
pub fn __sent_methods(telegram: &crate::Telegram) -> Vec<String> {
    let fake = telegram.fake.as_deref().expect("__sent_methods needs the fake");

    fake.sent_methods()
}

/// Attaches what the router would have matched, for this package's own tests.
#[doc(hidden)]
pub fn __test_with_match(ctx: &Context, command_args: Option<&str>, callback_data: Option<&str>) -> Context {
    ctx.with_match(command_args.map(str::to_owned), callback_data.map(str::to_owned))
}

/// Conversation internals, for this package's own tests.
#[doc(hidden)]
pub mod __conversation {
    pub use crate::conversation::store::{delete, load, save};
    pub use crate::conversation::{ConversationKey, Saved};
}
