use std::any::TypeId;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{Menu, MenuFlow, Screen};
use crate::handler::ErasedMiddleware;
use crate::{CallbackData, Context, callback_data};

type Boxed<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;

/// What a tap left behind: what happens to the message next, and the state to save.
pub(crate) struct Tapped {
    pub then: Then,
    pub state: Value,
}

/// A [`MenuFlow`], with the screen to draw for [`MenuFlow::Stay`].
pub(crate) enum Then {
    Redraw(Screen),
    Close,
    Delete,
}

/// A menu type with its type erased, so a bot can hold many of them.
pub(crate) trait Runtime: Send + Sync {
    /// Whether the saved `state` still deserializes into the menu, which a deploy that changed its fields can break.
    fn fits(&self, state: &Value) -> Result<(), serde_json::Error>;

    /// Whether `data` decodes as the menu's action.
    fn decodes(&self, data: &str) -> laravel::Result<()>;

    /// Runs `tap` on the saved `state` with the action in `data`.
    fn tap(&self, ctx: Context, state: Value, data: String) -> Boxed<Tapped>;
}

struct Typed<M>(PhantomData<fn() -> M>);

impl<M: Menu> Runtime for Typed<M> {
    fn fits(&self, state: &Value) -> Result<(), serde_json::Error> {
        M::deserialize(state).map(drop)
    }

    fn decodes(&self, data: &str) -> laravel::Result<()> {
        callback_data::decode::<M::Action>(data).map(drop)
    }

    fn tap(&self, ctx: Context, state: Value, data: String) -> Boxed<Tapped> {
        Box::pin(async move {
            let action = callback_data::decode::<M::Action>(&data)?;
            let mut menu: M = serde_json::from_value(state)?;
            let then = match menu.tap(ctx, action).await? {
                MenuFlow::Stay => Then::Redraw(menu.render().into_screen()),
                MenuFlow::Close => Then::Close,
                MenuFlow::Delete => Then::Delete,
            };

            Ok(Tapped {
                then,
                state: serde_json::to_value(&menu)?,
            })
        })
    }
}

/// One menu registered on a bot, with the middleware it was registered under.
pub(crate) struct Registered {
    pub name: &'static str,
    pub type_id: TypeId,
    pub prefix: &'static str,
    pub timeout: Duration,
    pub middleware: Vec<ErasedMiddleware>,
    pub runtime: Arc<dyn Runtime>,
}

impl Registered {
    pub(crate) fn new<M: Menu>(middleware: Vec<ErasedMiddleware>) -> Self {
        Self {
            name: M::NAME,
            type_id: TypeId::of::<M>(),
            prefix: <M::Action as CallbackData>::PREFIX,
            timeout: M::TIMEOUT,
            middleware,
            runtime: Arc::new(Typed::<M>(PhantomData)),
        }
    }
}
