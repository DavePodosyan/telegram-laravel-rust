use frankenstein::updates::UpdateContent;

use std::any::type_name;
use std::collections::HashMap;

use crate::Membership;
use crate::callback_data::{self, CallbackData, PAYLOAD, invalid_prefix, matches_prefix};
use crate::conversation::Registered;
use crate::handler::{
    DataHandler, ErasedHandler, ErasedMiddleware, Handler, Middleware, erase_handler, erase_middleware, with_value,
};
use crate::membership;
use crate::menu::Registered as RegisteredMenu;
use crate::payments::routes::invoice_payload;
use crate::payments::{Payload, decode_payload};
use crate::{Context, Conversation, Menu};

/// Collects the handlers of one bot.
pub struct Bot {
    routes: Vec<Route>,
    fallback: Option<Route>,
    middleware: Vec<ErasedMiddleware>,
    conversations: HashMap<&'static str, Registered>,
    menus: Vec<RegisteredMenu>,
    prefixes: HashMap<&'static str, String>,
    payments: Vec<Route>,
    memberships: Vec<Route>,
    inlines: Vec<Route>,
    /// The payload type each payment route kind uses a prefix for.
    payload_prefixes: HashMap<(Payment, &'static str), String>,
}

/// A function that declares a bot's handlers.
pub type RoutesFn = fn(&mut Bot);

type Predicate = Box<dyn Fn(&Context) -> bool + Send + Sync>;

enum Kind {
    Command(String),
    Message,
    Text(String),
    Callback(String),
    CallbackData {
        prefix: &'static str,
        name: &'static str,
        decodes: fn(&str) -> laravel::Result<()>,
    },
    Update,
    Membership,
    InlineQuery,
    ChosenInlineResult,
    Payment {
        payment: Payment,
        prefix: &'static str,
        name: &'static str,
        decodes: fn(&str) -> laravel::Result<()>,
    },
}

/// The updates a payment route handles.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Payment {
    /// A pre-checkout query, asking whether to take the payment.
    PreCheckout,
    /// A message with a `successful_payment`.
    Paid,
    /// A message with a `refunded_payment`.
    Refunded,
}

impl Payment {
    fn method(self) -> &'static str {
        match self {
            Self::PreCheckout => "pre_checkout",
            Self::Paid => "paid",
            Self::Refunded => "refunded",
        }
    }
}

/// One registered handler, with the middleware stack it was registered under.
pub struct Route {
    kind: Kind,
    handler: ErasedHandler,
    middleware: Vec<ErasedMiddleware>,
    filters: Vec<Predicate>,
    ends_conversation: bool,
    description: Option<String>,
}

/// What a route matched: the handler to run and what to attach to its [`Context`].
pub(crate) struct Match {
    pub handler: ErasedHandler,
    pub middleware: Vec<ErasedMiddleware>,
    pub command_args: Option<String>,
    pub callback_data: Option<String>,
    /// Whether the route ends the person's conversation instead of letting it handle the update.
    pub interrupts: bool,
}

/// Middleware that isn't registered yet.
///
/// Call `.group(...)` to scope it, or drop it to apply it to routes registered after this line.
pub struct MiddlewareScope<'a> {
    bot: &'a mut Bot,
    middleware: Option<ErasedMiddleware>,
}

impl Bot {
    pub(crate) fn new() -> Self {
        Self {
            routes: Vec::new(),
            fallback: None,
            middleware: Vec::new(),
            conversations: HashMap::new(),
            menus: Vec::new(),
            prefixes: HashMap::new(),
            payments: Vec::new(),
            memberships: Vec::new(),
            inlines: Vec::new(),
            payload_prefixes: HashMap::new(),
        }
    }

    /// Runs `handler` for a new message that starts with `/name`, such as `/name args` or `/name@this_bot`.
    ///
    /// # Panics
    ///
    /// Panics when `name` is empty, starts with `/`, or contains `@` or whitespace.
    pub fn command<H, A>(&mut self, name: &str, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        if let Some(bare) = name.strip_prefix('/') {
            let bare = bare.split(['@', ' ']).next().unwrap_or(bare);

            panic!(
                "Telegram command `{name}` starts with `/`. Pass the name without the slash: bot.command(`{bare}`, ..)."
            );
        }

        if name.is_empty() || name.contains(|c: char| c == '@' || c.is_whitespace()) {
            panic!(
                "Telegram command `{name}` isn't a command name. Pass one word without `/`, `@` or spaces, such as `start`; /start@this_bot matches it too."
            );
        }

        self.add(Kind::Command(name.to_owned()), handler)
    }

    /// Runs `handler` for a new message that isn't a command, for this bot or any other.
    pub fn message<H, A>(&mut self, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        self.add(Kind::Message, handler)
    }

    /// Runs `handler` for a new message whose text, trimmed, is exactly `text`, such as a
    /// [reply keyboard](crate::ReplyKeyboard) button's label. The match is case-sensitive.
    ///
    /// Like a command, it ends the person's conversation. [`bot.message(..)`](Self::message)
    /// routes skip the text. Routes with the same text are tried in order.
    ///
    /// # Panics
    ///
    /// Panics when `text` is empty or only whitespace.
    pub fn text<H, A>(&mut self, text: &str, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        if text.trim().is_empty() {
            panic!("Telegram text route is empty. Pass the button's label: bot.text(\"⚙️ Settings\", ..).");
        }

        self.add(Kind::Text(text.trim().to_owned()), handler)
    }

    /// Runs `handler` for a callback query whose data starts with `prefix`. An empty prefix matches every callback query with data.
    pub fn callback<H, A>(&mut self, prefix: &str, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        self.add(Kind::Callback(prefix.to_owned()), handler)
    }

    /// Runs `handler` for a button press carrying a `T`, written by [`Button::data`](crate::Button::data).
    ///
    /// `T` is the type of the handler's second parameter, which receives the decoded value; see
    /// [`DataHandler`]. `ctx.callback_data()` is what follows `PREFIX:`. Data with the prefix that
    /// doesn't decode as `T`, such as a button from an older version of the type, doesn't match, so
    /// later routes and the fallback get it.
    /// Like [`callback`](Self::callback) routes, it ends the person's conversation.
    ///
    /// # Panics
    ///
    /// Panics when `T::PREFIX` is empty, contains `:`, or is already used on this bot.
    pub fn callback_data<T: CallbackData, A>(&mut self, handler: impl DataHandler<T, A>) -> &mut Route {
        self.claim_prefix(T::PREFIX, &format!("bot.callback_data(..) for {}", type_name::<T>()));

        let kind = Kind::CallbackData {
            prefix: T::PREFIX,
            name: type_name::<T>(),
            decodes: |data| callback_data::decode::<T>(data).map(drop),
        };

        self.add(kind, with_value(handler, Context::data::<T>))
    }

    /// Reserves `prefix` for `owner`, so two kinds of buttons never share one.
    ///
    /// # Panics
    ///
    /// Panics when `prefix` is empty, contains `:`, or another owner claimed it on this bot.
    pub(crate) fn claim_prefix(&mut self, prefix: &'static str, owner: &str) {
        if let Some(problem) = invalid_prefix(prefix, owner) {
            panic!("{problem}");
        }

        if let Some(other) = self.prefixes.get(prefix) {
            panic!(
                "The callback data prefix `{prefix}` is used by both {other} and {owner} on this bot. Give each its own PREFIX so their buttons can be told apart."
            );
        }

        self.prefixes.insert(prefix, owner.to_owned());
    }

    /// Runs `handler` for a pre-checkout query whose invoice payload is a `T`, to approve or
    /// decline the payment before Telegram charges it.
    ///
    /// Returning `Ok` approves; returning [`decline`](crate::decline) declines with its reason; any
    /// other error, a panic, or taking longer than 8 seconds declines with a generic reason and
    /// reports the error. A pre-checkout query whose payload has the prefix of a `pre_checkout` or
    /// `paid` route but doesn't decode as any such route's type is declined with the generic
    /// reason; any other query that no route matches is approved. `T` is the type of the handler's
    /// second parameter, which receives the decoded payload. Pre-checkout queries never reach
    /// conversations, so `.ends_conversation()` has no effect, and neither has `.description(..)`.
    ///
    /// # Panics
    ///
    /// Panics when `T::PREFIX` is empty, contains `:`, or another type's pre-checkout route uses it.
    pub fn pre_checkout<T: Payload, A>(&mut self, handler: impl DataHandler<T, A>) -> &mut Route {
        self.add_payment::<T, A>(Payment::PreCheckout, handler)
    }

    /// Runs `handler` for a message with a `successful_payment` whose invoice payload is a `T`.
    ///
    /// `T` is the type of the handler's second parameter, which receives the decoded payload; the
    /// handler reads the payment with [`ctx.payment()`](Context::payment). Payment messages never
    /// reach conversations, menus, other routes or the fallback, but the handler may start or end
    /// the payer's conversation with [`ctx.start`](Context::start) or
    /// [`ctx.end_conversation`](Context::end_conversation).
    /// `.ends_conversation()` and `.description(..)` have no effect on it.
    ///
    /// # Panics
    ///
    /// Panics when `T::PREFIX` is empty, contains `:`, or another type's paid route uses it.
    pub fn paid<T: Payload, A>(&mut self, handler: impl DataHandler<T, A>) -> &mut Route {
        self.add_payment::<T, A>(Payment::Paid, handler)
    }

    /// Runs `handler` for a message with a `refunded_payment` whose invoice payload is a `T`.
    ///
    /// Like [`paid`](Self::paid), it may start or end the payer's conversation, and
    /// `.ends_conversation()` and `.description(..)` have no effect on it.
    ///
    /// # Panics
    ///
    /// Panics when `T::PREFIX` is empty, contains `:`, or another type's refunded route uses it.
    pub fn refunded<T: Payload, A>(&mut self, handler: impl DataHandler<T, A>) -> &mut Route {
        self.add_payment::<T, A>(Payment::Refunded, handler)
    }

    fn add_payment<T: Payload, A>(&mut self, payment: Payment, handler: impl DataHandler<T, A>) -> &mut Route {
        let owner = format!("bot.{}(..) for {}", payment.method(), type_name::<T>());

        if let Some(problem) = PAYLOAD.invalid_prefix(T::PREFIX, type_name::<T>()) {
            panic!("{problem}");
        }

        match self.payload_prefixes.get(&(payment, T::PREFIX)) {
            Some(other) if *other != owner => panic!(
                "The invoice payload prefix `{}` is used by both {other} and {owner} on this bot. Give each payload type its own PREFIX so their payments can be told apart.",
                T::PREFIX,
            ),
            Some(_) => {}
            None => {
                self.payload_prefixes.insert((payment, T::PREFIX), owner);
            }
        }

        let kind = Kind::Payment {
            payment,
            prefix: T::PREFIX,
            name: type_name::<T>(),
            decodes: |data| decode_payload::<T>(data).map(drop),
        };
        let route = self.route(kind, with_value(handler, Context::payload::<T>));
        self.payments.push(route);

        let last = self.payments.len() - 1;

        &mut self.payments[last]
    }

    /// Runs `handler` for a change to the bot's own place in a chat: a person blocking or
    /// unblocking it, or it being added to or removed from a group or channel. `handler`'s second
    /// parameter receives the [`Membership`].
    ///
    /// Once a bot has a membership route, `my_chat_member` updates reach only its membership
    /// routes, before menus and conversations: `update` routes and the fallback no longer see
    /// them, and one no route matches is ignored. A bot without one keeps them going to `update`
    /// routes and the fallback. `.ends_conversation()` and `.description(..)` have no effect on it.
    pub fn membership<A>(&mut self, handler: impl DataHandler<Membership, A>) -> &mut Route {
        let route = self.route(Kind::Membership, with_value(handler, Context::membership));
        self.memberships.push(route);

        let last = self.memberships.len() - 1;

        &mut self.memberships[last]
    }

    /// Runs `handler` for an inline query: someone typing `@yourbot something` in any chat.
    /// Answer it with [`ctx.answer_inline(..)`](Context::answer_inline).
    ///
    /// Once a bot has an inline query route, inline queries reach only its inline query routes,
    /// before menus and conversations: `update` routes and the fallback no longer see them, and
    /// one no route matches gets no answer. A bot without one keeps them going to `update` routes
    /// and the fallback. `.ends_conversation()` and `.description(..)` have no effect on it.
    pub fn inline_query<H, A>(&mut self, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        self.add_inline(Kind::InlineQuery, handler)
    }

    /// Runs `handler` when a person picks one of the bot's inline results. Read the pick with
    /// [`ctx.chosen_inline_result()`](Context::chosen_inline_result).
    ///
    /// Telegram sends these only after you enable inline feedback with BotFather's
    /// `/setinlinefeedback`. Once a bot has such a route, chosen results reach only its chosen
    /// result routes, the way inline queries reach inline query routes.
    pub fn chosen_inline_result<H, A>(&mut self, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        self.add_inline(Kind::ChosenInlineResult, handler)
    }

    fn add_inline<H, A>(&mut self, kind: Kind, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        let route = self.route(kind, handler);
        self.inlines.push(route);

        let last = self.inlines.len() - 1;

        &mut self.inlines[last]
    }

    /// Runs `handler` for an update of any kind.
    pub fn update<H, A>(&mut self, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        self.add(Kind::Update, handler)
    }

    /// Runs `handler` for an update no other route matched, wherever this is registered.
    ///
    /// # Panics
    ///
    /// Panics when the bot already has a fallback.
    pub fn fallback<H, A>(&mut self, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        assert!(
            self.fallback.is_none(),
            "A bot can have one fallback, and this one already has one. Remove the extra bot.fallback(..) call, or use bot.update(..) for a route that sees every update."
        );

        let route = self.route(Kind::Update, handler);

        self.fallback.insert(route)
    }

    /// Runs `middleware` before the handlers of the routes registered after it.
    pub fn middleware<M, A>(&mut self, middleware: M) -> MiddlewareScope<'_>
    where
        M: Middleware<A>,
    {
        MiddlewareScope {
            bot: self,
            middleware: Some(erase_middleware(middleware)),
        }
    }

    /// Registers a conversation, behind the middleware registered before this call.
    ///
    /// # Panics
    ///
    /// Panics when this bot already has a conversation with the same `NAME`.
    pub fn conversation<C: Conversation>(&mut self) -> &mut Self {
        let registered = Registered::new::<C>(self.middleware.clone());

        assert!(
            self.conversations.insert(C::NAME, registered).is_none(),
            "Two conversations are named `{}`. Give each conversation its own `NAME`.",
            C::NAME,
        );

        self
    }

    /// Registers a menu, behind the middleware registered before this call. Its taps reach it before any route.
    ///
    /// # Panics
    ///
    /// Panics when this bot already has a menu with the same `NAME`, or the menu's action `PREFIX`
    /// is empty, contains `:`, or is already used on this bot.
    pub fn menu<M: Menu>(&mut self) -> &mut Self {
        assert!(
            self.menu_named(M::NAME).is_none(),
            "Two menus are named `{}`. Give each menu its own `NAME`.",
            M::NAME,
        );

        let menu = RegisteredMenu::new::<M>(self.middleware.clone());
        self.claim_prefix(menu.prefix, &format!("bot.menu::<{}>()", type_name::<M>()));
        self.menus.push(menu);

        self
    }

    pub(crate) fn menu_named(&self, name: &str) -> Option<&RegisteredMenu> {
        self.menus.iter().find(|menu| menu.name == name)
    }

    /// The menu whose action prefix `data` carries.
    pub(crate) fn menu_for(&self, data: &str) -> Option<&RegisteredMenu> {
        self.menus.iter().find(|menu| matches_prefix(menu.prefix, data))
    }

    pub(crate) fn has_conversations(&self) -> bool {
        !self.conversations.is_empty()
    }

    pub(crate) fn registered(&self, name: &str) -> Option<&Registered> {
        self.conversations.get(name)
    }

    fn add<H, A>(&mut self, kind: Kind, handler: H) -> &mut Route
    where
        H: Handler<A>,
    {
        let route = self.route(kind, handler);

        self.routes.push(route);

        let last = self.routes.len() - 1;

        &mut self.routes[last]
    }

    fn route<H, A>(&self, kind: Kind, handler: H) -> Route
    where
        H: Handler<A>,
    {
        Route {
            kind,
            handler: erase_handler(handler),
            middleware: self.middleware.clone(),
            filters: Vec::new(),
            ends_conversation: false,
            description: None,
        }
    }

    /// Whether the bot handles nothing: no routes, fallback, conversations, menus or payment routes.
    pub(crate) fn is_empty(&self) -> bool {
        self.routes.is_empty()
            && self.fallback.is_none()
            && self.conversations.is_empty()
            && self.menus.is_empty()
            && self.payments.is_empty()
            && self.memberships.is_empty()
            && self.inlines.is_empty()
    }

    /// The commands `telegram:commands:sync` puts in the bot's menu: every command route with a
    /// description, as `(name, description)` in registration order.
    pub(crate) fn menu_commands(&self) -> Vec<(String, String)> {
        self.routes
            .iter()
            .filter_map(|route| match (&route.kind, &route.description) {
                (Kind::Command(name), Some(description)) => Some((name.clone(), description.clone())),
                _ => None,
            })
            .collect()
    }

    /// The first route that matches, in registration order, then the fallback.
    ///
    /// Without a `username`, commands addressed with `@` match no `command` route.
    pub(crate) fn find(&self, ctx: &Context, username: Option<&str>) -> Option<Match> {
        let claimed = self.claims_text(ctx);

        self.routes
            .iter()
            .chain(&self.fallback)
            .find_map(|route| route.matches(ctx, username, claimed))
    }

    /// Whether the message's trimmed text is the text of a `text` route, which `message` routes leave alone.
    fn claims_text(&self, ctx: &Context) -> bool {
        let Some(text) = ctx.message().and_then(|message| message.text.as_deref()).map(str::trim) else {
            return false;
        };

        self.routes
            .iter()
            .any(|route| matches!(&route.kind, Kind::Text(claimed) if claimed == text))
    }

    /// The first payment route, in registration order, that matches the update's invoice payload.
    pub(crate) fn find_payment(&self, ctx: &Context) -> Option<Match> {
        self.payments.iter().find_map(|route| route.matches(ctx, None, false))
    }

    /// Whether the bot has a membership route, which takes `my_chat_member` updates from `update` routes and the fallback.
    pub(crate) fn has_membership_routes(&self) -> bool {
        !self.memberships.is_empty()
    }

    /// The first membership route, in registration order, that matches the update.
    pub(crate) fn find_membership(&self, ctx: &Context) -> Option<Match> {
        self.memberships
            .iter()
            .find_map(|route| route.matches(ctx, None, false))
    }

    /// Whether the bot has a route for this kind of inline update (`chosen` picks chosen results
    /// over inline queries), which takes them from `update` routes and the fallback.
    pub(crate) fn has_inline_routes(&self, chosen: bool) -> bool {
        self.inlines
            .iter()
            .any(|route| matches!(route.kind, Kind::ChosenInlineResult) == chosen)
    }

    /// The first inline query or chosen result route, in registration order, that matches the update.
    pub(crate) fn find_inline(&self, ctx: &Context) -> Option<Match> {
        self.inlines.iter().find_map(|route| route.matches(ctx, None, false))
    }

    /// Whether a `pre_checkout` or `paid` route claims the invoice payload's prefix but none of
    /// those routes' types decodes it: a payment the bot couldn't check or deliver.
    pub(crate) fn rejects_payload(&self, data: &str) -> bool {
        let mut claiming = self
            .payments
            .iter()
            .filter_map(|route| match route.kind {
                Kind::Payment {
                    payment: Payment::PreCheckout | Payment::Paid,
                    prefix,
                    decodes,
                    ..
                } if matches_prefix(prefix, data) => Some(decodes),
                _ => None,
            })
            .peekable();

        claiming.peek().is_some() && claiming.all(|decodes| decodes(data).is_err())
    }

    /// Whether any route checks pre-checkout queries.
    pub(crate) fn checks_pre_checkout(&self) -> bool {
        self.payments.iter().any(|route| {
            matches!(
                route.kind,
                Kind::Payment {
                    payment: Payment::PreCheckout,
                    ..
                }
            )
        })
    }
}

impl Route {
    /// Only matches updates `predicate` accepts. Calling it again requires every predicate to accept.
    pub fn when(&mut self, predicate: impl Fn(&Context) -> bool + Send + Sync + 'static) -> &mut Self {
        self.filters.push(Box::new(predicate));

        self
    }

    /// Describes this command in the menu that `telegram:commands:sync` sends to Telegram.
    ///
    /// Commands without a description stay out of the menu, which hides them from people. Calling it again replaces the earlier text.
    ///
    /// # Panics
    ///
    /// Panics when this isn't a command route.
    pub fn description(&mut self, text: &str) -> &mut Self {
        assert!(
            matches!(self.kind, Kind::Command(_)),
            "Telegram routes: only command routes have descriptions. Call .description(..) on bot.command(..)."
        );

        self.description = Some(text.to_owned());

        self
    }

    /// Ends the person's conversation when this route matches, the way a command or callback route does.
    ///
    /// A conversation that captures everything still gets the update.
    pub fn ends_conversation(&mut self) -> &mut Self {
        self.ends_conversation = true;

        self
    }

    fn matches(&self, ctx: &Context, username: Option<&str>, claimed: bool) -> Option<Match> {
        let (command_args, callback_data) = match &self.kind {
            Kind::Command(name) => {
                let command = Command::parse(ctx)?;

                if command.name != name || !command.is_for(username) {
                    return None;
                }

                (command.args(), None)
            }
            Kind::Message => {
                ctx.message()?;

                if claimed || Command::parse(ctx).is_some() {
                    return None;
                }

                (None, None)
            }
            Kind::Text(text) => {
                if ctx.message()?.text.as_deref()?.trim() != text {
                    return None;
                }

                (None, None)
            }
            Kind::Callback(prefix) => {
                let UpdateContent::CallbackQuery(query) = &ctx.update().content else {
                    return None;
                };
                let data = query.data.as_deref()?.strip_prefix(prefix.as_str())?;

                (None, Some(data.to_owned()))
            }
            Kind::CallbackData { prefix, name, decodes } => {
                let UpdateContent::CallbackQuery(query) = &ctx.update().content else {
                    return None;
                };
                let data = query.data.as_deref().filter(|data| matches_prefix(prefix, data))?;

                if let Err(error) = decodes(data) {
                    tracing::debug!(
                        bot = ctx.bot_name(),
                        data,
                        r#type = name,
                        error = %error,
                        "Telegram callback data has the prefix of a typed route but doesn't decode; trying later routes"
                    );

                    return None;
                }

                let rest = data[prefix.len()..].strip_prefix(':').unwrap_or_default();

                (None, Some(rest.to_owned()))
            }
            Kind::Update => (None, None),
            Kind::Membership => {
                membership::of(ctx)?;

                (None, None)
            }
            Kind::InlineQuery => {
                ctx.inline_query()?;

                (None, None)
            }
            Kind::ChosenInlineResult => {
                ctx.chosen_inline_result()?;

                (None, None)
            }
            Kind::Payment {
                payment,
                prefix,
                name,
                decodes,
            } => {
                let data = invoice_payload(ctx)
                    .filter(|(kind, _)| kind == payment)
                    .map(|(_, data)| data)
                    .filter(|data| matches_prefix(prefix, data))?;

                if let Err(error) = decodes(data) {
                    tracing::debug!(
                        bot = ctx.bot_name(),
                        data,
                        r#type = name,
                        error = %error,
                        "A Telegram invoice payload has the prefix of a payment route but doesn't decode; trying later payment routes"
                    );

                    return None;
                }

                (None, None)
            }
        };

        if !self.filters.is_empty() {
            let matched = ctx.with_match(command_args.clone(), callback_data.clone());
            if !self.filters.iter().all(|filter| filter(&matched)) {
                return None;
            }
        }

        Some(Match {
            handler: self.handler.clone(),
            middleware: self.middleware.clone(),
            command_args,
            callback_data,
            interrupts: self.ends_conversation
                || matches!(
                    self.kind,
                    Kind::Command(_) | Kind::Text(_) | Kind::Callback(_) | Kind::CallbackData { .. }
                ),
        })
    }
}

impl<'a> MiddlewareScope<'a> {
    /// Applies the middleware only to the routes registered inside `routes`.
    pub fn group(mut self, routes: impl FnOnce(&mut Bot)) {
        let Some(middleware) = self.middleware.take() else {
            return;
        };
        let outer = self.bot.middleware.len();

        self.bot.middleware.push(middleware);
        routes(self.bot);
        self.bot.middleware.truncate(outer);
    }
}

impl Drop for MiddlewareScope<'_> {
    fn drop(&mut self) {
        if let Some(middleware) = self.middleware.take() {
            self.bot.middleware.push(middleware);
        }
    }
}

/// The leading `/name` or `/name@user` token of a message's text.
struct Command<'a> {
    name: &'a str,
    user: Option<&'a str>,
    rest: &'a str,
}

impl<'a> Command<'a> {
    fn parse(ctx: &'a Context) -> Option<Self> {
        let text = ctx.message()?.text.as_deref()?.strip_prefix('/')?;
        let (token, rest) = text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()));
        let (name, user) = match token.split_once('@') {
            Some((name, user)) => (name, Some(user)),
            None => (token, None),
        };

        Some(Self { name, user, rest })
    }

    fn is_addressed(&self) -> bool {
        self.user.is_some()
    }

    fn is_for(&self, username: Option<&str>) -> bool {
        match (self.user, username) {
            (None, _) => true,
            (Some(user), Some(username)) => user.eq_ignore_ascii_case(username),
            (Some(_), None) => false,
        }
    }

    fn args(&self) -> Option<String> {
        Some(self.rest.trim())
            .filter(|rest| !rest.is_empty())
            .map(str::to_owned)
    }
}

/// Whether the message's text starts with a command addressed with `@`, which needs the bot's username to match.
pub(crate) fn addressed_username(ctx: &Context) -> bool {
    Command::parse(ctx).is_some_and(|command| command.is_addressed())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use laravel::prelude::Inject;
    use laravel::testing::prelude::*;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use super::*;
    use crate::handler::run_chain;
    use crate::{Flow, Next, Telegram, TelegramServiceProvider};

    const USERNAME: Option<&str> = Some("default_test_bot");

    #[derive(Default)]
    struct Log(Mutex<Vec<String>>);

    impl Log {
        fn push(&self, entry: impl Into<String>) {
            self.0.lock().unwrap().push(entry.into());
        }

        fn entries(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    #[derive(Serialize, Deserialize)]
    struct First;

    #[derive(Serialize, Deserialize)]
    struct Second;

    macro_rules! conversation {
        ($type:ident, $name:literal) => {
            impl Conversation for $type {
                const NAME: &'static str = $name;

                async fn start(&mut self, _: Context) -> laravel::Result<Flow> {
                    Ok(Flow::Wait)
                }

                async fn handle(&mut self, _: Context) -> laravel::Result<Flow> {
                    Ok(Flow::Wait)
                }
            }
        };
    }

    conversation!(First, "signup");
    conversation!(Second, "signup");

    #[derive(Serialize, Deserialize)]
    struct Named;

    conversation!(Named, "c");

    #[test]
    #[should_panic(expected = "named `signup`. Give each conversation its own `NAME`")]
    fn registering_two_conversations_with_one_name_panics() {
        let mut bot = Bot::new();

        bot.conversation::<First>().conversation::<Second>();
    }

    #[test]
    fn conversations_capture_middleware_registered_before_them() {
        let mut bot = Bot::new();

        bot.conversation::<Named>();
        bot.middleware(guard);
        bot.conversation::<First>();

        assert_eq!(bot.registered("c").unwrap().middleware.len(), 0);
        assert_eq!(bot.registered("signup").unwrap().middleware.len(), 1);
    }

    fn noop(_: &mut Bot) {}

    fn app() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_providers(|providers| {
                providers.add(TelegramServiceProvider::routes(noop));
            })
            .with_services(|app| {
                app.instance(Log::default());
            })
            .create()
    }

    fn context(app: &Application, update: Value) -> Context {
        let telegram = app.swap(Telegram::fake());

        crate::testing::__test_context("default", telegram.bot("default"), update)
    }

    fn message(text: &str) -> Value {
        json!({"update_id": 1, "message": {
            "message_id": 1, "date": 0, "chat": {"id": 42, "type": "private"}, "text": text,
        }})
    }

    fn callback(data: Option<&str>) -> Value {
        json!({"update_id": 2, "callback_query": {
            "id": "cb", "chat_instance": "ci", "data": data,
            "from": {"id": 7, "is_bot": false, "first_name": "Ada"},
        }})
    }

    /// Dispatches like the webhook, then returns what ran.
    async fn dispatch(bot: &Bot, ctx: Context) -> Vec<String> {
        if let Some(m) = bot.find(&ctx, USERNAME) {
            let ctx = ctx.with_match(m.command_args, m.callback_data);

            run_chain(&m.middleware, m.handler, ctx).await.unwrap();
        }

        laravel::resolve::<Log>().await.unwrap().entries()
    }

    async fn one(_: Context, log: Inject<Log>) {
        log.push("one");
    }

    async fn two(_: Context, log: Inject<Log>) {
        log.push("two");
    }

    async fn start(_: Context, log: Inject<Log>) {
        log.push("start");
    }

    async fn tagged(ctx: Context, log: Inject<Log>) {
        log.push(format!("{:?}", ctx.callback_data().or(ctx.command_args())));
    }

    async fn guard(ctx: Context, next: Next, log: Inject<Log>) -> laravel::Result<()> {
        log.push("guard");

        next.run(ctx).await
    }

    fn matches(bot: &Bot, ctx: &Context) -> bool {
        bot.find(ctx, USERNAME).is_some()
    }

    #[laravel::test(app = app)]
    async fn routes_match_in_registration_order(app: Application) {
        let mut bot = Bot::new();
        bot.message(one);
        bot.message(two);

        assert_eq!(dispatch(&bot, context(&app, message("hi"))).await, ["one"]);
    }

    #[laravel::test(app = app)]
    async fn fallback_runs_last_wherever_registered(app: Application) {
        let mut bot = Bot::new();
        bot.fallback(one);
        bot.command("start", start);

        assert_eq!(dispatch(&bot, context(&app, message("/start"))).await, ["start"]);
        assert_eq!(dispatch(&bot, context(&app, message("hello"))).await, ["start", "one"]);
    }

    #[laravel::test(app = app)]
    async fn unmatched_updates_without_a_fallback_run_nothing(app: Application) {
        let mut bot = Bot::new();
        bot.command("start", start);

        assert!(dispatch(&bot, context(&app, message("hello"))).await.is_empty());
    }

    #[laravel::test(app = app)]
    async fn command_matching(app: Application) {
        let mut bot = Bot::new();
        bot.command("start", start);

        for text in [
            "/start",
            "/start@default_test_bot",
            "/start@Default_Test_Bot",
            "/start now",
        ] {
            assert!(matches(&bot, &context(&app, message(text))), "{text}");
        }

        for text in ["/start@other_bot", "/started", "/Start", "start", " /start"] {
            assert!(!matches(&bot, &context(&app, message(text))), "{text}");
        }
    }

    #[laravel::test(app = app)]
    async fn command_args_are_trimmed(app: Application) {
        let mut bot = Bot::new();
        bot.command("start", start);

        for (text, args) in [
            ("/start", None),
            ("/start   ", None),
            ("/start\nhello", Some("hello")),
            ("/start a b", Some("a b")),
            ("/start@default_test_bot  x ", Some("x")),
        ] {
            let found = bot.find(&context(&app, message(text)), USERNAME).unwrap();

            assert_eq!(found.command_args.as_deref(), args, "{text}");
        }
    }

    #[laravel::test(app = app)]
    async fn messages_exclude_every_command(app: Application) {
        let mut bot = Bot::new();
        bot.message(one);

        for text in ["hello", "", "hi /start"] {
            assert!(matches(&bot, &context(&app, message(text))), "{text}");
        }

        for text in [
            "/start",
            "/anything else",
            "/start@default_test_bot",
            "/start@other_bot",
        ] {
            assert!(!matches(&bot, &context(&app, message(text))), "{text}");
        }
    }

    #[laravel::test(app = app)]
    async fn commands_for_another_bot_reach_only_update_and_the_fallback(app: Application) {
        let mut bot = Bot::new();
        bot.command("start", start);
        bot.message(one);
        bot.fallback(two);

        assert_eq!(
            dispatch(&bot, context(&app, message("/start@other_bot"))).await,
            ["two"]
        );

        let ctx = context(&app, message("/start@default_test_bot"));
        let mut unknown = Bot::new();
        unknown.message(one);
        assert!(unknown.find(&ctx, None).is_none());
    }

    #[laravel::test(app = app)]
    async fn captions_are_not_commands(app: Application) {
        let photo = json!({"update_id": 3, "message": {
            "message_id": 1, "date": 0, "chat": {"id": 42, "type": "private"}, "caption": "/start",
        }});
        let mut commands = Bot::new();
        commands.command("start", start);
        let mut messages = Bot::new();
        messages.message(one);

        assert!(!matches(&commands, &context(&app, photo.clone())));
        assert!(matches(&messages, &context(&app, photo)));
    }

    #[laravel::test(app = app)]
    async fn edited_messages_are_not_matched_by_command_or_message(app: Application) {
        let edited = json!({"update_id": 4, "edited_message": {
            "message_id": 1, "date": 0, "chat": {"id": 42, "type": "private"}, "text": "/start",
        }});
        let mut bot = Bot::new();
        bot.command("start", start);
        bot.message(one);

        assert!(!matches(&bot, &context(&app, edited.clone())));

        bot.update(two);

        assert_eq!(dispatch(&bot, context(&app, edited)).await, ["two"]);
    }

    #[laravel::test(app = app)]
    async fn callback_prefixes(app: Application) {
        let mut bot = Bot::new();
        bot.callback("cards:", tagged);

        let found = bot.find(&context(&app, callback(Some("cards:5"))), USERNAME).unwrap();
        assert_eq!(found.callback_data.as_deref(), Some("5"));

        let found = bot.find(&context(&app, callback(Some("cards:"))), USERNAME).unwrap();
        assert_eq!(found.callback_data.as_deref(), Some(""));

        assert!(!matches(&bot, &context(&app, callback(None))));
        assert!(!matches(&bot, &context(&app, callback(Some("other:5")))));
        assert!(!matches(&bot, &context(&app, message("cards:5"))));
    }

    #[laravel::test(app = app)]
    async fn handlers_see_what_matched(app: Application) {
        let mut bot = Bot::new();
        bot.callback("cards:", tagged);

        assert_eq!(
            dispatch(&bot, context(&app, callback(Some("cards:5")))).await,
            ["Some(\"5\")"]
        );
    }

    #[laravel::test(app = app)]
    async fn update_matches_every_kind(app: Application) {
        let mut bot = Bot::new();
        bot.update(one);

        assert!(matches(&bot, &context(&app, message("hi"))));
        assert!(matches(&bot, &context(&app, callback(None))));
    }

    #[laravel::test(app = app)]
    async fn when_filters_a_route(app: Application) {
        let mut bot = Bot::new();
        bot.message(one).when(|ctx| ctx.text() == Some("yes"));
        bot.message(two);

        assert_eq!(dispatch(&bot, context(&app, message("yes"))).await, ["one"]);
        assert_eq!(dispatch(&bot, context(&app, message("no"))).await, ["one", "two"]);
    }

    #[laravel::test(app = app)]
    async fn when_sees_the_matched_command_args_and_stacks(app: Application) {
        let mut bot = Bot::new();
        bot.command("start", one)
            .when(|ctx| ctx.command_args() == Some("a"))
            .when(|ctx| ctx.text().is_some());

        assert!(matches(&bot, &context(&app, message("/start a"))));
        assert!(!matches(&bot, &context(&app, message("/start b"))));

        bot.command("never", two).when(|_| true).when(|_| false);

        assert!(!matches(&bot, &context(&app, message("/never"))));
    }

    #[laravel::test(app = app)]
    async fn middleware_applies_to_later_routes_only(app: Application) {
        let mut bot = Bot::new();
        bot.command("a", one);
        bot.middleware(guard);
        bot.command("b", two);

        assert_eq!(dispatch(&bot, context(&app, message("/a"))).await, ["one"]);
        assert_eq!(
            dispatch(&bot, context(&app, message("/b"))).await,
            ["one", "guard", "two"]
        );
    }

    #[laravel::test(app = app)]
    async fn group_middleware_stays_inside_the_group(app: Application) {
        let mut bot = Bot::new();
        bot.middleware(guard).group(|bot| {
            bot.command("x", one);
        });
        bot.command("y", two);

        assert_eq!(dispatch(&bot, context(&app, message("/x"))).await, ["guard", "one"]);
        assert_eq!(
            dispatch(&bot, context(&app, message("/y"))).await,
            ["guard", "one", "two"]
        );
    }

    #[laravel::test(app = app)]
    async fn groups_nest_and_apply_to_the_fallback(app: Application) {
        async fn inner(ctx: Context, next: Next, log: Inject<Log>) -> laravel::Result<()> {
            log.push("inner");

            next.run(ctx).await
        }

        let mut bot = Bot::new();
        bot.middleware(guard).group(|bot| {
            bot.middleware(inner).group(|bot| {
                bot.command("x", one);
            });
            bot.command("y", two);
            bot.fallback(start);
        });

        assert_eq!(
            dispatch(&bot, context(&app, message("/x"))).await,
            ["guard", "inner", "one"]
        );
        assert_eq!(
            dispatch(&bot, context(&app, message("/y"))).await,
            ["guard", "inner", "one", "guard", "two"]
        );
        assert_eq!(
            dispatch(&bot, context(&app, message("zzz"))).await,
            ["guard", "inner", "one", "guard", "two", "guard", "start"]
        );
    }

    #[laravel::test(app = app)]
    async fn fallback_captures_middleware_where_it_is_registered(app: Application) {
        let mut before = Bot::new();
        before.fallback(one);
        before.middleware(guard);

        let mut after = Bot::new();
        after.middleware(guard);
        after.fallback(one);

        assert_eq!(dispatch(&before, context(&app, message("zzz"))).await, ["one"]);
        assert_eq!(
            dispatch(&after, context(&app, message("zzz"))).await,
            ["one", "guard", "one"]
        );
    }

    #[laravel::test(app = app)]
    async fn addressed_commands_need_the_username(app: Application) {
        let mut bot = Bot::new();
        bot.command("start", start);
        let addressed = context(&app, message("/start@default_test_bot"));
        let plain = context(&app, message("/start"));

        assert!(bot.find(&addressed, None).is_none());
        assert!(bot.find(&plain, None).is_some());
        assert!(bot.find(&addressed, USERNAME).is_some());
    }

    #[test]
    #[should_panic(
        expected = "Telegram command `/start` starts with `/`. Pass the name without the slash: bot.command(`start`, ..)."
    )]
    fn command_names_reject_a_leading_slash() {
        Bot::new().command("/start", start);
    }

    #[test]
    fn command_names_reject_at_signs_whitespace_and_empty_names() {
        for name in ["", "start@my_bot", "start now", "start\n", " start"] {
            let message = std::panic::catch_unwind(|| {
                Bot::new().command(name, start);
            })
            .expect_err(name);
            let message = message.downcast_ref::<String>().unwrap();

            assert!(
                message.starts_with(&format!("Telegram command `{name}` isn't a command name.")),
                "{message}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "A bot can have one fallback")]
    fn a_second_fallback_panics() {
        let mut bot = Bot::new();
        bot.fallback(one);
        bot.fallback(two);
    }

    #[laravel::test(app = app)]
    async fn an_empty_callback_prefix_matches_every_callback_with_data(app: Application) {
        let mut bot = Bot::new();
        bot.callback("", tagged);

        let found = bot.find(&context(&app, callback(Some("x:1"))), USERNAME).unwrap();
        assert_eq!(found.callback_data.as_deref(), Some("x:1"));
        assert!(!matches(&bot, &context(&app, callback(None))));
    }

    #[derive(Serialize, Deserialize)]
    struct Pick {
        id: u32,
    }

    impl CallbackData for Pick {
        const PREFIX: &'static str = "pick";
    }

    #[derive(Serialize, Deserialize)]
    struct Refresh;

    impl CallbackData for Refresh {
        const PREFIX: &'static str = "refresh";
    }

    async fn picked(_: Context, _: Pick) {}

    async fn refreshed(_: Context, _: Refresh) {}

    #[laravel::test(app = app)]
    async fn typed_routes_match_decodable_data_and_interrupt(app: Application) {
        let mut bot = Bot::new();
        bot.callback_data(picked);
        bot.callback_data(refreshed);

        let found = bot.find(&context(&app, callback(Some("pick:5"))), USERNAME).unwrap();
        assert_eq!(found.callback_data.as_deref(), Some("5"));
        assert!(found.interrupts);

        let found = bot.find(&context(&app, callback(Some("refresh"))), USERNAME).unwrap();
        assert_eq!(found.callback_data.as_deref(), Some(""));

        for data in ["pick:x", "pick", "picks:5", "refresh:1"] {
            assert!(!matches(&bot, &context(&app, callback(Some(data)))), "{data}");
        }
        assert!(!matches(&bot, &context(&app, message("pick:5"))));
    }

    #[test]
    fn claiming_an_invalid_prefix_panics() {
        for prefix in ["", "a:b"] {
            let message = std::panic::catch_unwind(|| {
                Bot::new().claim_prefix(prefix, "the test");
            })
            .expect_err(prefix);
            let message = message.downcast_ref::<String>().unwrap();

            assert!(
                message.contains(&format!(
                    "prefix `{prefix}` of `the test` must be non-empty and contain no `:`"
                )),
                "{message}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "The callback data prefix `pick` is used by both the menu and the route on this bot")]
    fn claiming_a_prefix_twice_panics() {
        let mut bot = Bot::new();
        bot.claim_prefix("pick", "the menu");
        bot.claim_prefix("pick", "the route");
    }

    #[laravel::test(app = app)]
    async fn addressed_username_detects_at_commands(app: Application) {
        for (text, addressed) in [
            ("/start@bot", true),
            ("/start@bot args", true),
            ("/start", false),
            ("/start args@bot", false),
            ("hello@bot", false),
        ] {
            assert_eq!(addressed_username(&context(&app, message(text))), addressed, "{text}");
        }

        assert!(!addressed_username(&context(&app, callback(None))));
    }
}
