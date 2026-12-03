use std::sync::{Arc, Mutex};

use frankenstein::methods::{DeleteMessageParams, EditMessageReplyMarkupParams, EditMessageTextParams};
use frankenstein::types::{InlineKeyboardMarkup, MaybeInaccessibleMessage};
use frankenstein::updates::UpdateContent;
use frankenstein::{AsyncTelegramApi, ParseMode};
use serde_json::Value;

use super::registry::{Tapped, Then};
use super::store::{self, MenuKey, Saved};
use super::{Format, Registered, Screen};
use crate::Context;
use crate::client::describe;
use crate::conversation::{CacheUnavailable, beside, locked};
use crate::edit::not_modified;
use crate::handler::ErasedHandler;
use crate::router::Bot;
use crate::webhook::run_guarded;

/// The answer to a tap from someone other than the person who opened the menu.
const FOREIGN: &str = "This isn't your menu.";

/// The answer to a tap on a menu whose state is gone.
const EXPIRED: &str = "This menu has expired.";

/// Hands a tap on a registered menu's button to that menu: `None` when the update isn't one.
///
/// Menus are matched before routes, so a catch-all route registered earlier can't swallow their
/// taps. Data with the menu's prefix that doesn't decode as its action, such as an old button left
/// after a deploy changed the action, expires the menu.
///
/// Taps on one message run one at a time. On a bot with conversations they also wait for the
/// person's lock, and a conversation the tap starts or ends applies once it succeeds; the active
/// conversation itself never sees the tap.
pub(crate) async fn handle_tap(bot: &Bot, ctx: Context) -> Option<laravel::Result<()>> {
    let UpdateContent::CallbackQuery(query) = &ctx.update().content else {
        return None;
    };
    let data = query.data.as_deref()?;
    let menu = bot.menu_for(data)?;
    let (chat_id, message_id) = match query.message.as_ref()? {
        MaybeInaccessibleMessage::Message(message) => (message.chat.id, message.message_id),
        MaybeInaccessibleMessage::InaccessibleMessage(message) => (message.chat.id, message.message_id),
    };

    let key = MenuKey::new(ctx.bot_name(), chat_id, message_id);
    let data = data.to_owned();
    let lock = key.lock_name();

    Some(beside(bot, &ctx.clone(), || locked(&lock, || dispatch(menu, ctx, &key, data))).await)
}

async fn dispatch(menu: &Registered, ctx: Context, key: &MenuKey, data: String) -> laravel::Result<()> {
    if let Err(error) = menu.runtime.decodes(&data) {
        tracing::warn!(
            bot = ctx.bot_name(),
            data,
            menu = menu.name,
            error = %error,
            "Treating a Telegram menu as expired because a button's data has its prefix but doesn't decode as its action"
        );

        return forget(&ctx, key).await;
    }

    tap(menu, ctx, key, data).await
}

async fn tap(menu: &Registered, ctx: Context, key: &MenuKey, data: String) -> laravel::Result<()> {
    let Some(saved) = load(menu, key).await.map_err(CacheUnavailable::from)? else {
        return expire(&ctx, key).await;
    };

    if ctx.from()?.id != saved.owner {
        return ctx.answer_callback().text(FOREIGN).await;
    }

    let rest = data[menu.prefix.len()..].strip_prefix(':').unwrap_or_default();
    let ctx = ctx.with_match(None, Some(rest.to_owned()));

    let Some(tapped) = run(menu, &ctx, saved.state, data).await? else {
        return Ok(());
    };

    match tapped.then {
        Then::Redraw(screen) => {
            if !redraw(&ctx, key, screen).await? {
                return store::delete(key).await;
            }

            let saved = Saved {
                state: tapped.state,
                ..saved
            };

            if let Err(error) = store::save(key, &saved, menu.timeout).await {
                tracing::error!(
                    bot = key.bot(),
                    menu = menu.name,
                    error = %error,
                    "Couldn't save a Telegram menu after re-drawing it; its next tap starts from the state before this one"
                );
            }

            Ok(())
        }
        Then::Delete => {
            delete_message(&ctx, key).await?;

            store::delete(key).await
        }
        Then::Close => {
            remove_buttons(&ctx, key).await?;

            store::delete(key).await
        }
    }
}

/// The menu's saved state, dropping state that belongs to another menu or no longer fits this one.
async fn load(menu: &Registered, key: &MenuKey) -> laravel::Result<Option<Saved>> {
    let Some(saved) = store::load(key).await? else {
        return Ok(None);
    };

    let problem = if saved.name != menu.name {
        format!("it was saved by the `{}` menu", saved.name)
    } else if let Err(error) = menu.runtime.fits(&saved.state) {
        format!(
            "its state no longer matches the menu's fields ({error}); add #[serde(default)] to fields added since it was saved to keep such state"
        )
    } else {
        return Ok(Some(saved));
    };

    tracing::warn!(
        bot = key.bot(),
        menu = menu.name,
        key = key.cache_key(),
        "Treating a saved Telegram menu as expired because {problem}"
    );
    store::delete(key).await?;

    Ok(None)
}

/// Expires the menu and deletes its state.
async fn forget(ctx: &Context, key: &MenuKey) -> laravel::Result<()> {
    let expired = expire(ctx, key).await;

    store::delete(key).await?;

    expired
}

/// Tells the person the menu has expired and removes its buttons.
async fn expire(ctx: &Context, key: &MenuKey) -> laravel::Result<()> {
    let answered = ctx.answer_callback().text(EXPIRED).await;

    remove_buttons(ctx, key).await?;

    answered
}

/// Runs the menu's `tap` behind its middleware: `None` when a middleware didn't let it run.
async fn run(menu: &Registered, ctx: &Context, state: Value, data: String) -> laravel::Result<Option<Tapped>> {
    let outcome = Arc::new(Mutex::new(None));
    let handler: ErasedHandler = {
        let runtime = menu.runtime.clone();
        let outcome = outcome.clone();

        Arc::new(move |ctx| {
            let (runtime, state, data, outcome) = (runtime.clone(), state.clone(), data.clone(), outcome.clone());

            Box::pin(async move {
                let tapped = runtime.tap(ctx, state, data).await?;
                *outcome.lock().unwrap() = Some(tapped);

                Ok(())
            })
        })
    };

    run_guarded(&menu.middleware, handler, ctx.clone()).await?;

    let outcome = outcome.lock().unwrap().take();

    Ok(outcome)
}

/// Edits the menu's message to `screen`: `false` when the message is gone.
async fn redraw(ctx: &Context, key: &MenuKey, screen: Screen) -> laravel::Result<bool> {
    let params = EditMessageTextParams::builder()
        .chat_id(key.chat_id())
        .message_id(key.message_id())
        .text(screen.text)
        .maybe_parse_mode(parse_mode(screen.format))
        .reply_markup(screen.keyboard.into_inline()?)
        .build();

    settle(ctx.api().edit_message_text(&params).await.map(drop))
}

async fn remove_buttons(ctx: &Context, key: &MenuKey) -> laravel::Result<()> {
    let params = EditMessageReplyMarkupParams::builder()
        .chat_id(key.chat_id())
        .message_id(key.message_id())
        .reply_markup(InlineKeyboardMarkup::builder().inline_keyboard(Vec::new()).build())
        .build();

    settle(ctx.api().edit_message_reply_markup(&params).await.map(drop)).map(drop)
}

async fn delete_message(ctx: &Context, key: &MenuKey) -> laravel::Result<()> {
    let params = DeleteMessageParams::builder()
        .chat_id(key.chat_id())
        .message_id(key.message_id())
        .build();

    settle(ctx.api().delete_message(&params).await.map(drop)).map(drop)
}

/// Whether a call on the menu's message reached it: "not modified" counts, a message that's gone doesn't.
fn settle(result: Result<(), frankenstein::Error>) -> laravel::Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(error) if not_modified(&error) => Ok(true),
        Err(error) if gone(&error) => Ok(false),
        Err(error) => Err(laravel::abort_with(500, describe(&error))),
    }
}

/// Telegram's answers for a message that was deleted or can no longer be changed.
fn gone(error: &frankenstein::Error) -> bool {
    const GONE: &[&str] = &[
        "message to edit not found",
        "message can't be edited",
        "message to delete not found",
        "message can't be deleted",
    ];

    matches!(
        error,
        frankenstein::Error::Api(response)
            if response.error_code == 400 && GONE.iter().any(|gone| response.description.contains(gone))
    )
}

fn parse_mode(format: Format) -> Option<ParseMode> {
    match format {
        Format::Plain => None,
        Format::Html => Some(ParseMode::Html),
        Format::Markdown => Some(ParseMode::MarkdownV2),
    }
}
