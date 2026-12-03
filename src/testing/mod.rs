pub(crate) mod fake;

pub use fake::SentCall;

use crate::{Client, Context};

/// Builds a [`Context`] from update JSON, for this package's own tests.
#[doc(hidden)]
pub fn __test_context(bot: &str, client: Client, update: serde_json::Value) -> Context {
    let update = serde_json::from_value(update).expect("the test update should deserialize");

    Context::new(bot.to_owned(), client, update)
}

/// Attaches what the router would have matched, for this package's own tests.
#[doc(hidden)]
pub fn __test_with_match(ctx: &Context, command_args: Option<&str>, callback_data: Option<&str>) -> Context {
    ctx.with_match(command_args.map(str::to_owned), callback_data.map(str::to_owned))
}
