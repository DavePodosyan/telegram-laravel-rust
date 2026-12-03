mod common;

use std::sync::Mutex;

use common::configure;
use serde::{Deserialize, Serialize};
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, Conversation, Ended, Flow, Next, TelegramServiceProvider, start};

#[derive(Default)]
struct Calls(Mutex<Vec<String>>);

impl Calls {
    async fn push(entry: impl Into<String>) -> laravel::Result<()> {
        laravel::resolve::<Calls>().await?.0.lock().unwrap().push(entry.into());

        Ok(())
    }

    async fn all() -> Vec<String> {
        laravel::resolve::<Calls>().await.unwrap().0.lock().unwrap().clone()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Signup {
    step: SignupStep,
    name: String,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
enum SignupStep {
    #[default]
    Name,
    Age,
}

impl Conversation for Signup {
    const NAME: &'static str = "signup";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let Some(text) = ctx.text() else {
            Calls::push(format!("signup got data {:?}", ctx.callback_data())).await?;
            ctx.reply("Please answer with text.").await?;
            return Ok(Flow::Wait);
        };

        match text {
            "stop" => {
                ctx.end_conversation().await?;
                return Ok(Flow::Wait);
            }
            "boom" => {
                ctx.end_conversation().await?;
                return Err(laravel::abort_with(500, "the step broke"));
            }
            "instant" | "broken" => return Ok(Flow::Pass),
            _ => {}
        }

        match self.step {
            SignupStep::Name => {
                self.name = text.to_owned();
                self.step = SignupStep::Age;
                ctx.reply("How old are you?").await?;

                Ok(Flow::Wait)
            }
            SignupStep::Age if text == "checkout" => {
                ctx.start(Checkout::default()).await?;
                self.name = "changed after handing over".to_owned();

                Ok(Flow::Wait)
            }
            SignupStep::Age => {
                Calls::push(format!("signed up {} aged {text}", self.name)).await?;
                ctx.reply("Thanks, you're signed up.").await?;

                Ok(Flow::End)
            }
        }
    }

    async fn ended(&mut self, _: Context, reason: Ended) -> laravel::Result<()> {
        Calls::push(format!("signup ended: {reason:?}")).await
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Checkout {
    item: String,
}

impl Conversation for Checkout {
    const NAME: &'static str = "checkout";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What would you like?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }

    async fn ended(&mut self, _: Context, reason: Ended) -> laravel::Result<()> {
        Calls::push(format!("checkout ended: {reason:?}")).await
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Questionnaire {
    answers: Vec<String>,
    lets_commands_through: bool,
}

impl Conversation for Questionnaire {
    const NAME: &'static str = "questionnaire";
    const CAPTURES_EVERYTHING: bool = true;

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("Question 1?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let text = ctx.text().unwrap_or_default();

        if text == "again" {
            ctx.start(Questionnaire::default()).await?;
            return Ok(Flow::Wait);
        }

        if self.lets_commands_through && text.starts_with('/') {
            self.answers.push("changed before passing".to_owned());
            return Ok(Flow::Pass);
        }

        self.answers.push(text.to_owned());
        ctx.reply(format!("Question {}?", self.answers.len() + 1)).await?;

        Ok(Flow::Wait)
    }

    async fn ended(&mut self, _: Context, reason: Ended) -> laravel::Result<()> {
        Calls::push(format!("questionnaire ended: {reason:?}")).await
    }
}

#[derive(Serialize, Deserialize)]
struct Unregistered;

impl Conversation for Unregistered {
    const NAME: &'static str = "unregistered";

    async fn start(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }

    async fn handle(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }
}

#[derive(Serialize, Deserialize)]
struct Instant;

impl Conversation for Instant {
    const NAME: &'static str = "instant";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("All done at once.").await?;

        Ok(Flow::End)
    }

    async fn handle(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }
}

#[derive(Clone)]
struct Greeting(&'static str);

#[derive(Default, Serialize, Deserialize)]
struct Echo;

impl Conversation for Echo {
    const NAME: &'static str = "echo";

    async fn start(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply(ctx.get::<Greeting>()?.0).await?;

        Ok(Flow::Wait)
    }
}

async fn route(ctx: Context) -> laravel::Result<()> {
    ctx.reply("route").await?;

    Ok(())
}

async fn help(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Help is here.").await?;

    Ok(())
}

async fn menu(ctx: Context) -> laravel::Result<()> {
    ctx.reply(format!("Menu {}", ctx.callback_data().unwrap_or_default()))
        .await?;

    Ok(())
}

async fn quit(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Bye.").await?;

    Ok(())
}

async fn start_then_fail(ctx: Context) -> laravel::Result<()> {
    ctx.start(Checkout::default()).await?;

    Err(laravel::abort_with(500, "the route broke after starting"))
}

async fn open_questionnaire(ctx: Context) -> laravel::Result<()> {
    ctx.start(Questionnaire {
        lets_commands_through: true,
        ..Questionnaire::default()
    })
    .await
}

async fn require_profile(ctx: Context, next: Next) -> laravel::Result<()> {
    if ctx.conversation_active().await? {
        return next.run(ctx).await;
    }

    ctx.start(Questionnaire::default()).await
}

async fn start_unregistered(ctx: Context) -> laravel::Result<()> {
    ctx.start(Unregistered).await
}

async fn start_instant(ctx: Context) -> laravel::Result<()> {
    ctx.start(Instant).await
}

async fn greet(ctx: Context, next: Next) -> laravel::Result<()> {
    ctx.set(Greeting("hello from the conversation's middleware"));

    next.run(ctx).await
}

fn routes(bot: &mut Bot) {
    bot.conversation::<Signup>();
    bot.conversation::<Checkout>();
    bot.command("signup", start::<Signup>);
    bot.conversation::<Instant>();
    bot.command("unregistered", start_unregistered);
    bot.message(start_instant).when(|ctx| ctx.text() == Some("instant"));
    bot.conversation::<Questionnaire>();
    bot.command("questionnaire", start::<Questionnaire>);
    bot.command("open_questionnaire", open_questionnaire);
    bot.command("help", help);
    bot.callback("menu:", menu);
    bot.message(quit)
        .when(|ctx| ctx.text() == Some("quit"))
        .ends_conversation();
    bot.message(start_then_fail).when(|ctx| ctx.text() == Some("broken"));
    bot.message(route);
}

fn gated_routes(bot: &mut Bot) {
    bot.middleware(require_profile);
    bot.conversation::<Questionnaire>();
    bot.message(route);
}

fn guarded_routes(bot: &mut Bot) {
    bot.command("echo", start::<Echo>);
    bot.middleware(greet);
    bot.conversation::<Echo>();
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

fn gated() -> Application {
    configure(TelegramServiceProvider::routes(gated_routes))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

fn guarded() -> Application {
    configure(TelegramServiceProvider::routes(guarded_routes)).create()
}

fn texts(telegram: &Telegram) -> Vec<String> {
    telegram
        .sent("sendMessage")
        .iter()
        .map(|call| call.params["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[laravel::test(app = app)]
async fn starting_asks_the_first_question(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "What's your name?");
    let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
    assert_eq!(signup.step, SignupStep::Name);
}

#[laravel::test(app = app)]
async fn answers_go_to_the_conversation_not_the_routes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;

    assert_eq!(texts(&telegram), ["What's your name?", "How old are you?"]);
    let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
    assert_eq!(signup.name, "Dav");
    assert_eq!(signup.step, SignupStep::Age);
}

#[laravel::test(app = app)]
async fn ending_deletes_the_state(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;
    app.telegram().text("30").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Thanks, you're signed up.");
    assert_eq!(Calls::all().await, ["signed up Dav aged 30"]);
    assert!(app.telegram().conversation::<Signup>().await.is_none());

    app.telegram().text("hello").await;
    assert_eq!(texts(&telegram).last().unwrap(), "route");
}

#[laravel::test(app = app)]
async fn end_conversation_from_a_handler_cancels(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("stop").await;

    assert!(app.telegram().conversation::<Signup>().await.is_none());
    assert!(Calls::all().await.is_empty(), "ended ran: {:?}", Calls::all().await);

    app.telegram().text("hello").await;
    assert_eq!(texts(&telegram).last().unwrap(), "route");
}

#[laravel::test(app = app)]
async fn starting_from_a_step_hands_over(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;
    app.telegram().text("checkout").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "What would you like?");
    let checkout = app
        .telegram()
        .conversation::<Checkout>()
        .await
        .expect("checkout is active");
    assert_eq!(checkout.item, "");
    assert!(Calls::all().await.is_empty(), "ended ran: {:?}", Calls::all().await);
}

#[laravel::test(app = app)]
async fn starting_a_conversation_that_ends_at_once_still_replaces(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("instant").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "All done at once.");
    assert_eq!(Calls::all().await, ["signup ended: Replaced"]);
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}

#[laravel::test(app = app)]
async fn a_failing_step_keeps_the_previous_state(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;
    app.telegram().text("boom").allow_errors().await.assert_ok();

    let signup = app
        .telegram()
        .conversation::<Signup>()
        .await
        .expect("signup is still active");
    assert_eq!(signup.step, SignupStep::Age);
    assert_eq!(signup.name, "Dav");
    assert!(Calls::all().await.is_empty(), "ended ran: {:?}", Calls::all().await);
}

#[laravel::test(app = app)]
#[should_panic(expected = "bot.conversation::<")]
async fn start_without_registration_explains(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/unregistered").await;
}

#[laravel::test(app = app)]
async fn group_members_have_separate_conversations(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().chat(-100).from(1).text("/signup").await;
    app.telegram().chat(-100).from(2).text("hi").await;
    app.telegram().chat(-100).from(1).text("Dav").await;

    assert_eq!(texts(&telegram), ["What's your name?", "route", "How old are you?"]);
    let signup = app.telegram().chat(-100).from(1).conversation::<Signup>().await;
    assert_eq!(signup.expect("user 1's signup is active").name, "Dav");
    assert!(
        app.telegram()
            .chat(-100)
            .from(2)
            .conversation::<Signup>()
            .await
            .is_none()
    );
    assert!(app.telegram().from(1).conversation::<Signup>().await.is_none());
}

#[laravel::test(app = guarded)]
async fn steps_run_behind_the_conversations_middleware(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/echo").await;
    app.telegram().text("anything").await;

    telegram.assert_sent("sendMessage", |p| {
        p["text"] == "hello from the conversation's middleware"
    });
}

#[laravel::test(app = app)]
async fn a_command_interrupts_the_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;
    app.telegram().text("/help").await;

    assert_eq!(texts(&telegram).last().unwrap(), "Help is here.");
    assert_eq!(Calls::all().await, ["signup ended: Interrupted"]);
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}

#[laravel::test(app = app)]
async fn a_callback_route_interrupts_the_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().callback("menu:x").await;

    assert_eq!(texts(&telegram).last().unwrap(), "Menu x");
    assert_eq!(Calls::all().await, ["signup ended: Interrupted"]);
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}

#[laravel::test(app = app)]
async fn ends_conversation_makes_a_message_route_interrupt(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("quit").await;

    assert_eq!(texts(&telegram), ["What's your name?", "Bye."]);
    assert_eq!(Calls::all().await, ["signup ended: Interrupted"]);
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}

#[laravel::test(app = app)]
async fn restarting_the_same_conversation_starts_fresh(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;
    app.telegram().text("/signup").await;

    assert_eq!(
        texts(&telegram),
        ["What's your name?", "How old are you?", "What's your name?"]
    );
    assert_eq!(Calls::all().await, ["signup ended: Interrupted"]);
    let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
    assert_eq!(signup.name, "");
    assert_eq!(signup.step, SignupStep::Name);
}

#[laravel::test(app = app)]
async fn capturing_conversations_get_commands(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/questionnaire").await;
    app.telegram().text("/help").await;

    assert_eq!(texts(&telegram), ["Question 1?", "Question 2?"]);
    let questionnaire = app
        .telegram()
        .conversation::<Questionnaire>()
        .await
        .expect("questionnaire is active");
    assert_eq!(questionnaire.answers, ["/help"]);
    assert!(Calls::all().await.is_empty(), "ended ran: {:?}", Calls::all().await);
}

#[laravel::test(app = app)]
async fn pass_lets_the_update_through_and_keeps_state(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/open_questionnaire").await;
    app.telegram().text("blue").await;
    app.telegram().text("/help").await;

    assert_eq!(texts(&telegram), ["Question 1?", "Question 2?", "Help is here."]);
    let questionnaire = app
        .telegram()
        .conversation::<Questionnaire>()
        .await
        .expect("questionnaire is still active");
    assert_eq!(questionnaire.answers, ["blue"]);
    assert!(questionnaire.lets_commands_through);
    assert!(Calls::all().await.is_empty(), "ended ran: {:?}", Calls::all().await);
}

#[laravel::test(app = app)]
async fn a_route_after_pass_can_replace_the_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/open_questionnaire").await;
    app.telegram().text("/signup").await;

    assert_eq!(texts(&telegram), ["Question 1?", "What's your name?"]);
    assert_eq!(Calls::all().await, ["questionnaire ended: Replaced"]);
    let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
    assert_eq!(signup.step, SignupStep::Name);
}

#[laravel::test(app = app)]
async fn buttons_on_old_messages_reach_the_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().callback("old:1").await;

    assert_eq!(texts(&telegram), ["What's your name?", "Please answer with text."]);
    assert_eq!(Calls::all().await, ["signup got data None"]);
    let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
    assert_eq!(signup.step, SignupStep::Name);
}

#[laravel::test(app = app)]
async fn a_route_that_starts_then_fails_saves_nothing(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("broken").allow_errors().await.assert_ok();

    assert!(app.telegram().conversation::<Checkout>().await.is_none());
}

#[laravel::test(app = app)]
async fn a_route_after_pass_that_starts_then_fails_keeps_the_conversation(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;
    app.telegram().text("broken").allow_errors().await.assert_ok();

    let signup = app
        .telegram()
        .conversation::<Signup>()
        .await
        .expect("signup is still active");
    assert_eq!(signup.name, "Dav");
    assert_eq!(signup.step, SignupStep::Age);
    assert!(Calls::all().await.is_empty(), "ended ran: {:?}", Calls::all().await);
}

#[laravel::test(app = gated)]
async fn gate_middleware_doesnt_restart_its_own_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("hi").await;
    app.telegram().text("blue").await;
    app.telegram().text("green").await;

    assert_eq!(texts(&telegram), ["Question 1?", "Question 2?", "Question 3?"]);
    let questionnaire = app
        .telegram()
        .conversation::<Questionnaire>()
        .await
        .expect("questionnaire is active");
    assert_eq!(questionnaire.answers, ["blue", "green"]);
}

#[laravel::test(app = app)]
#[should_panic(expected = "already handling this update")]
async fn starting_the_running_conversation_explains(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/questionnaire").await;
    app.telegram().text("again").await;
}
