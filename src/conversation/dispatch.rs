use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use laravel::cache::{self, LockTimeout};
use serde_json::Value;

use super::store::{self, ConversationKey, Saved};
use super::{Ended, Flow, Intent, Registered};
use crate::dedupe::InFlight;
use crate::handler::ErasedHandler;
use crate::router::{Bot, Match};
use crate::webhook::run_guarded;
use crate::{Context, menu};

/// How long one update may hold the person's lock: the route timeout.
const LOCK_TTL: Duration = Duration::from_secs(30);

/// How long an update waits for the person's lock before the webhook asks Telegram to resend it.
const LOCK_WAIT: Duration = Duration::from_secs(25);

/// The conversation the person behind an update is in, with its saved state.
struct Active<'a> {
    registered: &'a Registered,
    state: Value,
}

/// Hands an update to the person's active conversation, or to the bot's routes when they have none.
///
/// Updates from one person run one at a time, so each sees the state the previous one saved. A bot
/// without conversations skips the lock.
pub(crate) async fn handle_update(bot: &Bot, ctx: Context, username: Option<&str>) -> laravel::Result<()> {
    let key = ConversationKey::for_update(&ctx).filter(|_| bot.has_conversations());

    let Some(key) = key else {
        return route(bot, ctx, username).await;
    };

    locked(&key.lock_name(), || converse(bot, ctx, username, &key)).await
}

/// Runs `handle` for an update that never reaches the person's conversation, such as a menu tap,
/// then applies the start or end it recorded.
///
/// It runs under the person's lock, so it can't race their conversation. A bot without
/// conversations skips the lock.
pub(crate) async fn beside<Fut>(bot: &Bot, ctx: &Context, handle: impl FnOnce() -> Fut) -> laravel::Result<()>
where
    Fut: Future<Output = laravel::Result<()>>,
{
    let Some(key) = ConversationKey::for_update(ctx).filter(|_| bot.has_conversations()) else {
        return handle().await;
    };

    locked(&key.lock_name(), || async {
        let active = load(bot, &key).await.map_err(CacheUnavailable::from)?;

        handle().await?;

        apply(ctx, &key, active, None).await
    })
    .await
}

/// Runs `callback` holding the lock `name`, waiting up to [`LOCK_WAIT`] for it.
///
/// A failure taking the lock is the cache store's, unless the wait ran out.
pub(crate) async fn locked<T, Fut>(name: &str, callback: impl FnOnce() -> Fut) -> laravel::Result<T>
where
    Fut: Future<Output = laravel::Result<T>>,
{
    let running = AtomicBool::new(false);

    cache::lock(name, LOCK_TTL)
        .map_err(CacheUnavailable::from)?
        .block(LOCK_WAIT)
        .get(|| {
            running.store(true, Ordering::Relaxed);

            callback()
        })
        .await
        .map_err(|error| {
            if running.load(Ordering::Relaxed) || error.is::<LockTimeout>() {
                error
            } else {
                CacheUnavailable::from(error).into()
            }
        })
}

/// Whether `error` is an update giving up on waiting for the person's lock or a menu's, or finding
/// another copy of itself still being handled.
pub(crate) fn is_busy(error: &laravel::Error) -> bool {
    error.is::<InFlight>()
        || error.downcast_ref::<LockTimeout>().is_some_and(|timeout| {
            timeout.name().starts_with(store::PREFIX) || timeout.name().starts_with(menu::store::PREFIX)
        })
}

/// Whether `error` is the cache store failing before the update reached a handler, which Telegram should resend.
pub(crate) fn is_cache_unavailable(error: &laravel::Error) -> bool {
    error.is::<CacheUnavailable>()
}

/// The cache store failing while an update takes a lock or loads the conversation or menu it's for.
#[derive(Debug)]
pub(crate) struct CacheUnavailable(Box<dyn std::error::Error + Send + Sync>);

impl From<laravel::Error> for CacheUnavailable {
    fn from(error: laravel::Error) -> Self {
        Self(error.into())
    }
}

impl fmt::Display for CacheUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The cache store failed before the Telegram update reached its handler: {}. Check the store that CACHE_STORE names; Telegram sends the update again.",
            self.0
        )
    }
}

impl std::error::Error for CacheUnavailable {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.0)
    }
}

async fn converse(bot: &Bot, ctx: Context, username: Option<&str>, key: &ConversationKey) -> laravel::Result<()> {
    let Some(active) = load(bot, key).await.map_err(CacheUnavailable::from)? else {
        route(bot, ctx.clone(), username).await?;

        return apply(&ctx, key, None, None).await;
    };

    let matched = if active.registered.captures_everything {
        None
    } else {
        bot.find(&ctx, username)
    };

    if let Some(matched) = matched.as_ref().filter(|matched| matched.interrupts) {
        end(active, &ctx, Ended::Interrupted).await?;
        store::delete(key).await?;
        run(matched, ctx.clone()).await?;

        return apply(&ctx, key, None, None).await;
    }

    match step(&active, &ctx).await? {
        Some((Flow::Pass, _)) => {
            ctx.set_running_conversation(None);

            match matched {
                Some(matched) => run(&matched, ctx.clone()).await?,
                None => route(bot, ctx.clone(), username).await?,
            }

            let kept = Some((Flow::Wait, active.state.clone()));

            apply(&ctx, key, Some(active), kept).await
        }
        flow => apply(&ctx, key, Some(active), flow).await,
    }
}

/// The person's active conversation, dropping saved state the bot can no longer run.
async fn load<'a>(bot: &'a Bot, key: &ConversationKey) -> laravel::Result<Option<Active<'a>>> {
    let Some(saved) = store::load(key).await? else {
        return Ok(None);
    };

    let Some(registered) = bot.registered(&saved.name) else {
        tracing::warn!(
            bot = key.bot(),
            conversation = saved.name,
            "Dropping a saved Telegram conversation that isn't registered on the bot; register it with bot.conversation::<..>() if it should continue"
        );
        store::delete(key).await?;

        return Ok(None);
    };

    if let Err(error) = registered.runtime.fits(&saved.state) {
        tracing::warn!(
            bot = key.bot(),
            conversation = saved.name,
            error = %error,
            "Dropping a saved Telegram conversation whose state no longer matches its fields; add #[serde(default)] to fields added since it was saved to keep such state"
        );
        store::delete(key).await?;

        return Ok(None);
    }

    Ok(Some(Active {
        registered,
        state: saved.state,
    }))
}

async fn route(bot: &Bot, ctx: Context, username: Option<&str>) -> laravel::Result<()> {
    let Some(matched) = bot.find(&ctx, username) else {
        tracing::debug!(
            bot = ctx.bot_name(),
            update_id = ctx.update().update_id,
            "No Telegram route matched the update"
        );

        return Ok(());
    };

    run(&matched, ctx).await
}

async fn run(matched: &Match, ctx: Context) -> laravel::Result<()> {
    let ctx = ctx.with_match(matched.command_args.clone(), matched.callback_data.clone());

    run_guarded(&matched.middleware, matched.handler.clone(), ctx).await
}

/// Runs the conversation's `handle` behind its middleware: `None` when a middleware didn't let it run.
async fn step(active: &Active<'_>, ctx: &Context) -> laravel::Result<Option<(Flow, Value)>> {
    let outcome = Arc::new(Mutex::new(None));
    let handler: ErasedHandler = {
        let runtime = active.registered.runtime.clone();
        let state = active.state.clone();
        let outcome = outcome.clone();

        Arc::new(move |ctx| {
            let (runtime, state, outcome) = (runtime.clone(), state.clone(), outcome.clone());

            Box::pin(async move {
                let result = runtime.handle(ctx, state).await?;
                *outcome.lock().unwrap() = Some(result);

                Ok(())
            })
        })
    };

    ctx.set_running_conversation(Some(active.registered.name));
    run_guarded(&active.registered.middleware, handler, ctx.clone()).await?;

    let outcome = outcome.lock().unwrap().take();

    Ok(outcome)
}

/// Runs the conversation's `ended` hook behind its middleware.
async fn end(active: Active<'_>, ctx: &Context, reason: Ended) -> laravel::Result<()> {
    let runtime = active.registered.runtime.clone();
    let state = active.state;
    let handler: ErasedHandler = Arc::new(move |ctx| {
        let (runtime, state) = (runtime.clone(), state.clone());

        Box::pin(async move { runtime.ended(ctx, state, reason).await })
    });

    run_guarded(&active.registered.middleware, handler, ctx.clone()).await
}

/// Saves or deletes the conversation once the update succeeded: a recorded start or end wins over the step's flow.
async fn apply(
    ctx: &Context,
    key: &ConversationKey,
    active: Option<Active<'_>>,
    flow: Option<(Flow, Value)>,
) -> laravel::Result<()> {
    let Some((intent, recorded_by)) = ctx.take_intent() else {
        return match (active, flow) {
            (Some(active), Some((Flow::Wait, state))) => {
                let saved = Saved {
                    name: active.registered.name.to_owned(),
                    state,
                };

                store::save(key, &saved, active.registered.timeout).await
            }
            (_, Some((Flow::End, _))) => store::delete(key).await,
            _ => Ok(()),
        };
    };

    let outgoing = active.filter(|active| Some(active.registered.name) != recorded_by);

    match intent {
        Intent::End(reason) => {
            if let Some(outgoing) = outgoing {
                end(outgoing, ctx, reason).await?;
            }

            store::delete(key).await
        }
        Intent::Start { name, state, timeout } => {
            if let Some(outgoing) = outgoing {
                end(outgoing, ctx, Ended::Replaced).await?;
            }

            let saved = Saved {
                name: name.to_owned(),
                state,
            };

            store::save(key, &saved, timeout).await
        }
    }
}
