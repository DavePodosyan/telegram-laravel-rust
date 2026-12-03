/// Collects the handlers of one bot.
pub struct Bot {}

impl Bot {
    #[expect(dead_code, reason = "the router builds bots in a later task")]
    pub(crate) fn new() -> Self {
        Self {}
    }
}

/// A function that declares a bot's handlers.
pub type RoutesFn = fn(&mut Bot);
