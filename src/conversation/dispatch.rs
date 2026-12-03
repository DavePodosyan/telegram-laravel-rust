use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::registry::StepError;
use super::store::{self, ConversationKey, Saved};
use super::{Ended, Flow, Intent, Registered};
use crate::Context;
use crate::handler::ErasedHandler;
use crate::router::{Bot, Match};
use crate::webhook::run_guarded;

/// The conversation the person behind an update is in, with its saved state.
struct Active<'a> {
    registered: &'a Registered,
    state: Value,
}

/// Hands an update to the person's active conversation, or to the bot's routes when they have none.
pub(crate) async fn handle_update(bot: &Bot, ctx: Context, username: Option<&str>) -> laravel::Result<()> {
    let Some(key) = ConversationKey::for_update(&ctx) else {
        return route(bot, ctx, username).await;
    };

    let Some(active) = load(bot, &key).await? else {
        route(bot, ctx.clone(), username).await?;

        return apply(&ctx, &key, None, None).await;
    };

    let matched = if active.registered.captures_everything {
        None
    } else {
        bot.find(&ctx, username)
    };

    if let Some(matched) = matched.as_ref().filter(|matched| matched.interrupts) {
        end(active, &ctx, Ended::Interrupted).await?;
        store::delete(&key).await?;
        run(matched, ctx.clone()).await?;

        return apply(&ctx, &key, None, None).await;
    }

    match step(&active, &ctx).await? {
        Some((Flow::Pass, _)) => {
            ctx.set_running_conversation(None);

            match matched {
                Some(matched) => run(&matched, ctx.clone()).await?,
                None => route(bot, ctx.clone(), username).await?,
            }

            apply(&ctx, &key, Some(active), None).await
        }
        flow => apply(&ctx, &key, Some(active), flow).await,
    }
}

async fn load<'a>(bot: &'a Bot, key: &ConversationKey) -> laravel::Result<Option<Active<'a>>> {
    let Some(saved) = store::load(key).await? else {
        return Ok(None);
    };

    Ok(bot.registered(&saved.name).map(|registered| Active {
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
                let result = runtime.handle(ctx, state).await.map_err(StepError::into_error)?;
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

        Box::pin(async move { runtime.ended(ctx, state, reason).await.map_err(StepError::into_error) })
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
