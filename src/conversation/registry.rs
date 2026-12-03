use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{Conversation, Ended, Flow};
use crate::Context;
use crate::handler::ErasedMiddleware;

type Boxed<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;

/// A conversation type with its type erased, so a bot can hold many of them.
pub(crate) trait Runtime: Send + Sync {
    /// Whether the saved `state` still deserializes into the conversation, which a deploy that changed its fields can break.
    fn fits(&self, state: &Value) -> Result<(), serde_json::Error>;

    /// Runs `handle` on the saved `state`, returning the flow and the state to save.
    fn handle(&self, ctx: Context, state: Value) -> Boxed<(Flow, Value)>;

    fn ended(&self, ctx: Context, state: Value, reason: Ended) -> Boxed<()>;
}

struct Typed<C>(PhantomData<fn() -> C>);

impl<C: Conversation> Runtime for Typed<C> {
    fn fits(&self, state: &Value) -> Result<(), serde_json::Error> {
        C::deserialize(state).map(drop)
    }

    fn handle(&self, ctx: Context, state: Value) -> Boxed<(Flow, Value)> {
        Box::pin(async move {
            let mut conversation: C = serde_json::from_value(state)?;
            let flow = conversation.handle(ctx).await?;

            Ok((flow, serde_json::to_value(&conversation)?))
        })
    }

    fn ended(&self, ctx: Context, state: Value, reason: Ended) -> Boxed<()> {
        Box::pin(async move {
            let mut conversation: C = serde_json::from_value(state)?;

            conversation.ended(ctx, reason).await
        })
    }
}

/// One conversation registered on a bot, with the middleware it was registered under.
pub(crate) struct Registered {
    pub name: &'static str,
    pub timeout: Duration,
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
