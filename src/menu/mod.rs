//! Inline menus: one message whose text and buttons are re-drawn from saved state as the person taps.

pub(crate) mod dispatch;
mod registry;
pub(crate) mod store;

use std::any::{TypeId, type_name};
use std::marker::PhantomData;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::webhook::Routers;
use crate::{Button, CallbackData, Context, Keyboard};

pub(crate) use registry::Registered;

/// What a tap wants to happen to the menu next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuFlow {
    /// Save the state and re-draw the message from `render`.
    Stay,
    /// Forget the state and remove the buttons, keeping the last text.
    Close,
    /// Forget the state and delete the message.
    Delete,
}

/// A message whose text and buttons are drawn from the struct's fields, kept in the cache between taps.
///
/// Register it with [`bot.menu::<M>()`](crate::Bot::menu), then open it with [`open::<M>`](open)
/// or [`ctx.open(value)`](Context::open). Only the person who opened it can tap it.
pub trait Menu: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Names this menu in the cache. Give each menu of a bot its own.
    const NAME: &'static str;

    /// How long the menu waits for the next tap before it is forgotten.
    const TIMEOUT: Duration = Duration::from_secs(3600);

    /// The data its buttons carry. Its `PREFIX` belongs to this menu on the bot.
    type Action: CallbackData;

    /// The message's text and buttons for the current state.
    fn render(&self) -> View<Self::Action>;

    /// Runs when the owner taps one of the menu's buttons.
    fn tap(&mut self, ctx: Context, action: Self::Action) -> impl Future<Output = laravel::Result<MenuFlow>> + Send;
}

/// A menu's text and buttons, whose actions are the menu's `A`.
#[must_use]
pub struct View<A> {
    text: String,
    format: Format,
    keyboard: Keyboard,
    action: PhantomData<fn() -> A>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Format {
    #[default]
    Plain,
    Html,
    Markdown,
}

impl<A: CallbackData> View<A> {
    /// A screen with this text and no buttons yet.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            format: Format::Plain,
            keyboard: Keyboard::new(),
            action: PhantomData,
        }
    }

    /// Reads the text as Telegram HTML.
    pub fn html(mut self) -> Self {
        self.format = Format::Html;
        self
    }

    /// Reads the text as Telegram MarkdownV2.
    pub fn markdown(mut self) -> Self {
        self.format = Format::Markdown;
        self
    }

    /// Adds a row of buttons below the earlier ones.
    pub fn row(mut self, buttons: impl IntoIterator<Item = MenuButton<A>>) -> Self {
        self.keyboard = self.keyboard.row(buttons.into_iter().map(|button| button.button));
        self
    }

    /// The screen's text, as `render` drew it.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The buttons row by row as (label, data) pairs, where data is a button's encoded callback
    /// data or its URL: `view.rows()?[0][0] == ("Language", "settings:Languages")`.
    ///
    /// Fails with the reason a send would when a button's value can't be encoded.
    pub fn rows(&self) -> laravel::Result<Vec<Vec<(&str, &str)>>> {
        self.keyboard.rows()
    }

    pub(crate) fn into_screen(self) -> Screen {
        Screen {
            text: self.text,
            format: self.format,
            keyboard: self.keyboard,
        }
    }
}

/// A view with its action type erased, ready to send.
pub(crate) struct Screen {
    pub text: String,
    pub format: Format,
    pub keyboard: Keyboard,
}

/// One button of a menu: an [`action`] of the menu, or a link.
#[must_use]
pub struct MenuButton<A> {
    button: Button,
    action: PhantomData<fn() -> A>,
}

impl<A> MenuButton<A> {
    /// A button that opens `url`.
    pub fn url(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            button: Button::url(text, url),
            action: PhantomData,
        }
    }
}

/// A menu button that runs the menu's `tap` with `value` when pressed.
///
/// When `value` can't be encoded, drawing the menu fails with the reason before anything is sent.
pub fn action<A: CallbackData>(text: impl Into<String>, value: A) -> MenuButton<A> {
    MenuButton {
        button: Button::data(text, value),
        action: PhantomData,
    }
}

/// A handler that opens `M::default()`: `bot.command("settings", open::<Settings>)`.
pub async fn open<M: Menu + Default>(ctx: Context) -> laravel::Result<()> {
    ctx.open(M::default()).await
}

/// Sends `menu` drawn from `render` in the update's chat and forum topic, then saves it for the sender.
pub(crate) async fn send<M: Menu>(ctx: &Context, menu: M) -> laravel::Result<()> {
    let (Ok(owner), Ok(chat_id)) = (ctx.from(), ctx.chat_id()) else {
        return Err(laravel::abort_with(
            500,
            format!(
                "This Telegram update (`{}`) can't open a menu. Only updates with a sender and a chat can; open it from a command, message or callback route.",
                ctx.kind(),
            ),
        ));
    };
    let owner = owner.id;

    let routers = laravel::resolve::<Routers>().await?;

    if !routers
        .0
        .get(ctx.bot_name())
        .and_then(|bot| bot.menu_named(M::NAME))
        .is_some_and(|registered| registered.type_id == TypeId::of::<M>())
    {
        return Err(laravel::abort_with(
            500,
            format!(
                "The `{}` menu isn't registered on the `{}` Telegram bot. Add `bot.menu::<{}>()` to the bot's routes.",
                M::NAME,
                ctx.bot_name(),
                type_name::<M>(),
            ),
        ));
    }

    let screen = menu.render().into_screen();
    let reply = ctx.reply(screen.text).keyboard(screen.keyboard);
    let reply = match screen.format {
        Format::Plain => reply,
        Format::Html => reply.html(),
        Format::Markdown => reply.markdown(),
    };
    let message = reply.await?;

    let key = store::MenuKey::new(ctx.bot_name(), chat_id, message.message_id);
    let saved = store::Saved {
        name: M::NAME.to_owned(),
        owner,
        state: serde_json::to_value(&menu)?,
    };

    store::save(&key, &saved, M::TIMEOUT).await
}
