use std::pin::Pin;
use std::sync::Arc;

use laravel::prelude::Inject;

use crate::Context;

pub(crate) type BoxFuture = Pin<Box<dyn Future<Output = laravel::Result<()>> + Send>>;
pub(crate) type ErasedHandler = Arc<dyn Fn(Context) -> BoxFuture + Send + Sync>;
pub(crate) type ErasedMiddleware = Arc<dyn Fn(Context, Next) -> BoxFuture + Send + Sync>;

/// An `async fn` that answers a Telegram update.
#[diagnostic::on_unimplemented(
    message = "`{Self}` isn't a Telegram handler",
    label = "expected `async fn(Context, Inject<A>, …) -> laravel::Result<()>`",
    note = "a handler takes `Context` first, then up to 8 `Inject<T>` services, and returns `laravel::Result<()>` or `()`; read config with `laravel::config().section::<T>()`"
)]
pub trait Handler<Args>: Clone + Send + Sync + 'static {
    fn call(&self, ctx: Context) -> BoxFuture;
}

/// An `async fn` that answers a typed route, taking the value the route decoded.
///
/// [`Bot::callback_data`](crate::Bot::callback_data), [`pre_checkout`](crate::Bot::pre_checkout),
/// [`paid`](crate::Bot::paid) and [`refunded`](crate::Bot::refunded) take one, and `T` is the
/// type of its second parameter:
///
/// ```
/// use telegram_laravel::prelude::*;
/// # #[derive(serde::Serialize, serde::Deserialize)] struct Vote { poll: u32 }
/// # impl CallbackData for Vote { const PREFIX: &'static str = "vote"; }
///
/// async fn vote(ctx: Context, vote: Vote) -> laravel::Result<()> {
///     ctx.reply(format!("Counted for poll {}", vote.poll)).await?;
///
///     Ok(())
/// }
///
/// fn routes(bot: &mut Bot) {
///     bot.callback_data(vote);
/// }
/// ```
///
/// A handler that doesn't take the value isn't one:
///
/// ```compile_fail,E0277
/// use telegram_laravel::prelude::*;
/// # #[derive(serde::Serialize, serde::Deserialize)] struct Vote;
/// # impl CallbackData for Vote { const PREFIX: &'static str = "vote"; }
///
/// async fn plain(_: Context) {}
///
/// fn routes(bot: &mut Bot) {
///     bot.callback_data(plain);
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` isn't a typed Telegram handler",
    label = "expected `async fn(Context, T, Inject<S>, …) -> laravel::Result<()>`",
    note = "a typed route's handler takes `Context`, then the decoded value `T`, then up to 8 `Inject<S>` services, and returns `laravel::Result<()>` or `()`"
)]
pub trait DataHandler<T, Args>: Clone + Send + Sync + 'static {
    fn call(&self, ctx: Context, value: T) -> BoxFuture;
}

/// An `async fn` that runs before a handler and decides whether it runs.
#[diagnostic::on_unimplemented(
    message = "`{Self}` isn't a Telegram middleware",
    label = "expected `async fn(Context, Next, Inject<A>, …) -> laravel::Result<()>`",
    note = "a middleware takes `Context` and `Next`, then up to 8 `Inject<T>` services, and returns `laravel::Result<()>` or `()`; read config with `laravel::config().section::<T>()`"
)]
pub trait Middleware<Args>: Clone + Send + Sync + 'static {
    fn call(&self, ctx: Context, next: Next) -> BoxFuture;
}

/// What a handler or middleware may return.
pub trait IntoHandlerResult {
    fn into_result(self) -> laravel::Result<()>;
}

impl IntoHandlerResult for () {
    fn into_result(self) -> laravel::Result<()> {
        Ok(())
    }
}

impl IntoHandlerResult for laravel::Result<()> {
    fn into_result(self) -> laravel::Result<()> {
        self
    }
}

/// The rest of the middleware chain, ending with the handler.
pub struct Next {
    middleware: Arc<[ErasedMiddleware]>,
    position: usize,
    handler: ErasedHandler,
}

impl Next {
    /// Runs the next middleware, or the handler when none is left.
    pub async fn run(self, ctx: Context) -> laravel::Result<()> {
        match self.middleware.get(self.position).cloned() {
            Some(middleware) => {
                let next = Next {
                    position: self.position + 1,
                    ..self
                };

                middleware(ctx, next).await
            }
            None => (self.handler)(ctx).await,
        }
    }
}

/// Runs `handler` behind `middleware`, outermost first.
pub(crate) fn run_chain(middleware: &[ErasedMiddleware], handler: ErasedHandler, ctx: Context) -> BoxFuture {
    let next = Next {
        middleware: middleware.into(),
        position: 0,
        handler,
    };

    Box::pin(next.run(ctx))
}

pub(crate) fn erase_handler<Args>(handler: impl Handler<Args>) -> ErasedHandler {
    Arc::new(move |ctx| handler.call(ctx))
}

/// A plain handler that decodes the route's value with `decode` and passes it to `handler`.
pub(crate) fn with_value<T: Send + 'static, A>(
    handler: impl DataHandler<T, A>,
    decode: fn(&Context) -> laravel::Result<T>,
) -> impl Handler<(Context,)> {
    move |ctx: Context| {
        let handler = handler.clone();

        async move {
            let value = decode(&ctx)?;

            handler.call(ctx, value).await
        }
    }
}

pub(crate) fn erase_middleware<Args>(middleware: impl Middleware<Args>) -> ErasedMiddleware {
    Arc::new(move |ctx, next| middleware.call(ctx, next))
}

macro_rules! impl_handler_and_middleware {
    ($($service:ident $var:ident),*) => {
        impl<F, Fut, $($service,)*> Handler<(Context, $(Inject<$service>,)*)> for F
        where
            F: Fn(Context, $(Inject<$service>,)*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output: IntoHandlerResult> + Send + 'static,
            $($service: ?Sized + Send + Sync + 'static,)*
        {
            fn call(&self, ctx: Context) -> BoxFuture {
                let handler = self.clone();

                Box::pin(async move {
                    $(let $var = laravel::resolve::<$service>().await?;)*

                    handler(ctx, $($var,)*).await.into_result()
                })
            }
        }

        impl<F, Fut, V, $($service,)*> DataHandler<V, (Context, V, $(Inject<$service>,)*)> for F
        where
            F: Fn(Context, V, $(Inject<$service>,)*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output: IntoHandlerResult> + Send + 'static,
            V: Send + 'static,
            $($service: ?Sized + Send + Sync + 'static,)*
        {
            fn call(&self, ctx: Context, value: V) -> BoxFuture {
                let handler = self.clone();

                Box::pin(async move {
                    $(let $var = laravel::resolve::<$service>().await?;)*

                    handler(ctx, value, $($var,)*).await.into_result()
                })
            }
        }

        impl<F, Fut, $($service,)*> Middleware<(Context, Next, $(Inject<$service>,)*)> for F
        where
            F: Fn(Context, Next, $(Inject<$service>,)*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output: IntoHandlerResult> + Send + 'static,
            $($service: ?Sized + Send + Sync + 'static,)*
        {
            fn call(&self, ctx: Context, next: Next) -> BoxFuture {
                let middleware = self.clone();

                Box::pin(async move {
                    $(let $var = laravel::resolve::<$service>().await?;)*

                    middleware(ctx, next, $($var,)*).await.into_result()
                })
            }
        }
    };
}

impl_handler_and_middleware!();
impl_handler_and_middleware!(T1 t1);
impl_handler_and_middleware!(T1 t1, T2 t2);
impl_handler_and_middleware!(T1 t1, T2 t2, T3 t3);
impl_handler_and_middleware!(T1 t1, T2 t2, T3 t3, T4 t4);
impl_handler_and_middleware!(T1 t1, T2 t2, T3 t3, T4 t4, T5 t5);
impl_handler_and_middleware!(T1 t1, T2 t2, T3 t3, T4 t4, T5 t5, T6 t6);
impl_handler_and_middleware!(T1 t1, T2 t2, T3 t3, T4 t4, T5 t5, T6 t6, T7 t7);
impl_handler_and_middleware!(T1 t1, T2 t2, T3 t3, T4 t4, T5 t5, T6 t6, T7 t7, T8 t8);

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use laravel::testing::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::router::Bot;
    use crate::{Context, Telegram, TelegramServiceProvider};

    #[derive(Default)]
    struct Counter(AtomicUsize);

    #[derive(Default)]
    struct Trail(Mutex<Vec<&'static str>>);

    impl Trail {
        fn push(&self, step: &'static str) {
            self.0.lock().unwrap().push(step);
        }

        fn steps(&self) -> Vec<&'static str> {
            self.0.lock().unwrap().clone()
        }
    }

    struct NotRegistered;

    fn noop(_: &mut Bot) {}

    fn app() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_providers(|providers| {
                providers.add(TelegramServiceProvider::routes(noop));
            })
            .with_services(|app| {
                app.instance(Counter::default());
                app.instance(Trail::default());
            })
            .create()
    }

    fn context(app: &Application) -> Context {
        let telegram = app.swap(Telegram::fake());
        let update = json!({"update_id": 1, "message": {
            "message_id": 1,
            "date": 0,
            "chat": {"id": 42, "type": "private"},
            "text": "hi",
        }});

        crate::testing::__test_context("default", telegram.bot("default"), update)
    }

    async fn counter() -> usize {
        laravel::resolve::<Counter>().await.unwrap().0.load(SeqCst)
    }

    async fn trail() -> Vec<&'static str> {
        laravel::resolve::<Trail>().await.unwrap().steps()
    }

    async fn count(_: Context, counter: Inject<Counter>) -> laravel::Result<()> {
        counter.0.fetch_add(1, SeqCst);

        Ok(())
    }

    async fn record(_: Context, trail: Inject<Trail>) {
        trail.push("handler");
    }

    async fn first(ctx: Context, next: Next, trail: Inject<Trail>) -> laravel::Result<()> {
        trail.push("a");

        let result = next.run(ctx).await;

        trail.push("a out");

        result
    }

    async fn second(ctx: Context, next: Next, trail: Inject<Trail>) -> laravel::Result<()> {
        trail.push("b");

        let result = next.run(ctx).await;

        trail.push("b out");

        result
    }

    async fn fail(_: Context) -> laravel::Result<()> {
        Err(laravel::Error::msg("handler failed"))
    }

    async fn stop(_: Context, _: Next) {}

    async fn remember(ctx: Context, next: Next) -> laravel::Result<()> {
        ctx.set(5u8);

        next.run(ctx).await
    }

    async fn add_remembered(ctx: Context, counter: Inject<Counter>) -> laravel::Result<()> {
        counter.0.fetch_add(ctx.get::<u8>()?.into(), SeqCst);

        Ok(())
    }

    async fn needs_missing(_: Context, _: Inject<NotRegistered>) {}

    async fn middleware_needs_missing(_: Context, _: Next, _: Inject<NotRegistered>) {}

    #[laravel::test(app = app)]
    async fn handlers_receive_injected_services(app: Application) {
        let handler = erase_handler(count);

        handler(context(&app)).await.unwrap();

        assert_eq!(counter().await, 1);
    }

    #[laravel::test(app = app)]
    async fn unit_returning_handlers_work(app: Application) {
        async fn quiet(_: Context) {}

        assert!(erase_handler(quiet)(context(&app)).await.is_ok());
    }

    #[laravel::test(app = app)]
    async fn middleware_runs_outermost_first_and_can_stop(app: Application) {
        let middleware = [erase_middleware(first), erase_middleware(second)];

        run_chain(&middleware, erase_handler(record), context(&app))
            .await
            .unwrap();
        assert_eq!(trail().await, ["a", "b", "handler", "b out", "a out"]);

        run_chain(&[erase_middleware(stop)], erase_handler(record), context(&app))
            .await
            .unwrap();
        assert_eq!(trail().await, ["a", "b", "handler", "b out", "a out"]);
    }

    #[laravel::test(app = app)]
    async fn handler_errors_propagate_through_middleware(app: Application) {
        let middleware = [erase_middleware(first), erase_middleware(second)];

        let error = run_chain(&middleware, erase_handler(fail), context(&app))
            .await
            .unwrap_err();

        assert!(error.to_string().contains("handler failed"), "{error}");
        assert_eq!(trail().await, ["a", "b", "b out", "a out"]);
    }

    #[laravel::test(app = app)]
    async fn middleware_can_set_values_for_the_handler(app: Application) {
        run_chain(
            &[erase_middleware(remember)],
            erase_handler(add_remembered),
            context(&app),
        )
        .await
        .unwrap();

        assert_eq!(counter().await, 5);
    }

    #[laravel::test(app = app)]
    async fn missing_services_fail_with_the_type(app: Application) {
        let error = erase_handler(needs_missing)(context(&app)).await.unwrap_err();

        assert!(error.to_string().contains("NotRegistered"), "{error}");
    }

    #[laravel::test(app = app)]
    async fn missing_middleware_services_fail_with_the_type(app: Application) {
        let error = run_chain(
            &[erase_middleware(middleware_needs_missing)],
            erase_handler(record),
            context(&app),
        )
        .await
        .unwrap_err();

        assert!(error.to_string().contains("NotRegistered"), "{error}");
        assert!(trail().await.is_empty());
    }

    #[test]
    fn handlers_middleware_and_typed_handlers_accept_eight_services() {
        type S = Counter;

        #[expect(clippy::too_many_arguments, reason = "the largest handler shape")]
        async fn handler(
            _: Context,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
        ) {
        }

        #[expect(clippy::too_many_arguments, reason = "the largest middleware shape")]
        async fn middleware(
            _: Context,
            _: Next,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
        ) {
        }

        #[expect(clippy::too_many_arguments, reason = "the largest typed handler shape")]
        async fn typed(
            _: Context,
            _: u8,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
            _: Inject<S>,
        ) {
        }

        erase_handler(handler);
        erase_middleware(middleware);
        erase_handler(with_value(typed, |_| Ok(0u8)));
    }
}
