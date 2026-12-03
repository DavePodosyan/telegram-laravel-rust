use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{Conversation, Ended, Flow};
use crate::Context;
use crate::handler::ErasedMiddleware;

type Boxed<T> = Pin<Box<dyn Future<Output = Result<T, StepError>> + Send>>;

/// Why running a conversation's code failed.
pub(crate) enum StepError {
    /// The saved state no longer deserializes into the conversation, for example after a deploy changed its fields.
    Stale(laravel::Error),
    /// The conversation's own code returned this error.
    Failed(laravel::Error),
}

impl StepError {
    pub(crate) fn into_error(self) -> laravel::Error {
        match self {
            Self::Stale(error) | Self::Failed(error) => error,
        }
    }
}

/// A conversation type with its type erased, so a bot can hold many of them.
pub(crate) trait Runtime: Send + Sync {
    /// Runs `handle` on the saved `state`, returning the flow and the state to save.
    fn handle(&self, ctx: Context, state: Value) -> Boxed<(Flow, Value)>;

    fn ended(&self, ctx: Context, state: Value, reason: Ended) -> Boxed<()>;
}

struct Typed<C>(PhantomData<fn() -> C>);

fn restore<C: Conversation>(state: Value) -> Result<C, StepError> {
    serde_json::from_value(state).map_err(|error| {
        StepError::Stale(laravel::abort_with(
            500,
            format!(
                "The saved state of the `{}` conversation no longer matches its fields: {error}. Add `#[serde(default)]` to fields added since it was saved, or let it expire.",
                C::NAME,
            ),
        ))
    })
}

impl<C: Conversation> Runtime for Typed<C> {
    fn handle(&self, ctx: Context, state: Value) -> Boxed<(Flow, Value)> {
        Box::pin(async move {
            let mut conversation = restore::<C>(state)?;
            let flow = conversation.handle(ctx).await.map_err(StepError::Failed)?;
            let state = serde_json::to_value(&conversation).map_err(|error| StepError::Failed(error.into()))?;

            Ok((flow, state))
        })
    }

    fn ended(&self, ctx: Context, state: Value, reason: Ended) -> Boxed<()> {
        Box::pin(async move {
            let mut conversation = restore::<C>(state)?;

            conversation.ended(ctx, reason).await.map_err(StepError::Failed)
        })
    }
}

/// One conversation registered on a bot, with the middleware it was registered under.
pub(crate) struct Registered {
    pub name: &'static str,
    pub timeout: Duration,
    #[expect(dead_code, reason = "read once commands can interrupt conversations")]
    pub captures_everything: bool,
    pub middleware: Vec<ErasedMiddleware>,
    pub runtime: Arc<dyn Runtime>,
}

impl Registered {
    pub(crate) fn new<C: Conversation>(middleware: Vec<ErasedMiddleware>) -> Self {
        Self {
            name: C::NAME,
            timeout: C::TIMEOUT,
            captures_everything: C::CAPTURES_EVERYTHING,
            middleware,
            runtime: Arc::new(Typed::<C>(PhantomData)),
        }
    }
}
