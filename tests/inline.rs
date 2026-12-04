mod common;

use common::configure;
use frankenstein::AsyncTelegramApi;
use frankenstein::inline_mode::{InlineQueryResult, InlineQueryResultLocation};
use frankenstein::methods::SendMessageParams;
use frankenstein::updates::UpdateContent;
use serde::{Deserialize, Serialize};
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Button, Context, Conversation, Flow, InlineResult, Keyboard, TelegramServiceProvider};
#[derive(Debug, Default, Serialize, Deserialize)]
struct Signup;

impl Conversation for Signup {
    const NAME: &'static str = "signup";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("Hello").await?;

        Ok(Flow::End)
    }
}

async fn signup(ctx: Context) -> laravel::Result<()> {
    ctx.start(Signup).await
}

async fn cats(ctx: Context) -> laravel::Result<()> {
    ctx.answer_inline([InlineResult::article("a1", "Cats", "Cats are great")])
        .await
}

/// Tells the sender which route ran, since inline updates have no chat to reply in.
async fn note(ctx: Context, text: &str) -> laravel::Result<()> {
    let sender = match &ctx.update().content {
        UpdateContent::InlineQuery(query) => query.from.id,
        UpdateContent::ChosenInlineResult(chosen) => chosen.from.id,
        _ => return Err(laravel::abort(500)),
    };
    let params = SendMessageParams::builder().chat_id(sender as i64).text(text).build();

    ctx.api()
        .send_message(&params)
        .await
        .map_err(|error| laravel::abort_with(500, error.to_string()))?;

    Ok(())
}

async fn update(ctx: Context) -> laravel::Result<()> {
    note(ctx, "update").await
}

async fn fallback(ctx: Context) -> laravel::Result<()> {
    note(ctx, "fallback").await
}

fn with_routes(routes: fn(&mut Bot)) -> Application {
    configure(TelegramServiceProvider::routes(routes)).create()
}

fn inline() -> Application {
    with_routes(|bot| {
        bot.inline_query(cats);
    })
}

#[laravel::test(app = inline)]
async fn answers_inline_with_article(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("cats").await.assert_ok();

    telegram.assert_answered_inline(|params| {
        params["results"][0]["title"] == "Cats"
            && params["results"][0]["type"] == "article"
            && params["results"][0]["input_message_content"]["message_text"] == "Cats are great"
            && params["inline_query_id"].is_string()
    });
}

async fn echo(ctx: Context) -> laravel::Result<()> {
    let title = format!(
        "{}|{}",
        ctx.inline_query().unwrap_or("none"),
        ctx.inline_offset().unwrap_or("none")
    );

    ctx.answer_inline([InlineResult::article("a1", title, "text")]).await
}

fn query_text_and_offset_app() -> Application {
    with_routes(|bot| {
        bot.inline_query(echo);
    })
}

#[laravel::test(app = query_text_and_offset_app)]
async fn query_text_and_offset(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("cats").offset("10").await.assert_ok();
    app.telegram().inline_query("dogs").await.assert_ok();

    telegram.assert_answered_inline(|params| params["results"][0]["title"] == "cats|10");
    telegram.assert_answered_inline(|params| params["results"][0]["title"] == "dogs|");
}

async fn options(ctx: Context) -> laravel::Result<()> {
    ctx.answer_inline([InlineResult::article("a1", "Cats", "text")])
        .cache_time(60)
        .personal()
        .next_offset("20")
        .button("Sign in", "login")
        .await
}

fn answer_options_app() -> Application {
    with_routes(|bot| {
        bot.inline_query(options);
    })
}

#[laravel::test(app = answer_options_app)]
async fn answer_options(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("cats").await.assert_ok();

    telegram.bot("default").assert_answered_inline(|params| {
        params["cache_time"] == 60
            && params["is_personal"] == true
            && params["next_offset"] == "20"
            && params["button"]["text"] == "Sign in"
            && params["button"]["start_parameter"] == "login"
    });
}

async fn media(ctx: Context) -> laravel::Result<()> {
    let location = InlineQueryResultLocation::builder()
        .id("raw")
        .latitude(1.5)
        .longitude(2.5)
        .title("Here")
        .build();
    let keyboard = Keyboard::new().row([Button::url("Open", "https://example.com")]);

    ctx.answer_inline([
        InlineResult::photo("p1", "https://example.com/a.jpg", "https://example.com/a-thumb.jpg")
            .description("A photo")
            .into(),
        InlineResult::cached_photo("p2", "file-id").keyboard(keyboard).into(),
        InlineQueryResult::from(location),
    ])
    .await
}

fn photo_and_raw_results_app() -> Application {
    with_routes(|bot| {
        bot.inline_query(media);
    })
}

#[laravel::test(app = photo_and_raw_results_app)]
async fn photo_and_raw_results(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("pics").await.assert_ok();

    telegram.assert_answered_inline(|params| {
        let results = &params["results"];

        results[0]["type"] == "photo"
            && results[0]["photo_url"] == "https://example.com/a.jpg"
            && results[0]["thumbnail_url"] == "https://example.com/a-thumb.jpg"
            && results[0]["description"] == "A photo"
            && results[1]["photo_file_id"] == "file-id"
            && results[1]["reply_markup"]["inline_keyboard"][0][0]["url"] == "https://example.com"
            && results[2]["type"] == "location"
            && results[2]["id"] == "raw"
    });
}

fn unmatched_inline_query_is_not_answered_app() -> Application {
    with_routes(|bot| {
        bot.inline_query(cats).when(|_| false);
        bot.update(fallback);
        bot.fallback(fallback);
    })
}

#[laravel::test(app = unmatched_inline_query_is_not_answered_app)]
async fn unmatched_inline_query_is_not_answered(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("cats").await.assert_ok();

    telegram.assert_not_answered_inline();
    telegram.assert_nothing_sent();
}

fn without_inline_route_app() -> Application {
    with_routes(|bot| {
        bot.update(update);
        bot.fallback(fallback);
    })
}

#[laravel::test(app = without_inline_route_app)]
async fn without_inline_route_update_and_fallback_still_see_it(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("cats").await.assert_ok();
    app.telegram().chosen_inline_result("a1", "cats").await.assert_ok();

    // The update route takes each; the fallback only sees what no route took.
    telegram.assert_sent_times("sendMessage", 2);
    telegram.assert_sent("sendMessage", |params| params["text"] == "update");
    telegram.assert_not_answered_inline();
}

async fn chosen(ctx: Context) -> laravel::Result<()> {
    let chosen = ctx.chosen_inline_result().expect("a chosen inline result");
    let text = format!("{}:{}", chosen.result_id, chosen.query);

    note(ctx.clone(), &text).await
}

fn chosen_result_reaches_its_route_app() -> Application {
    with_routes(|bot| {
        bot.chosen_inline_result(chosen);
        bot.fallback(fallback);
    })
}

#[laravel::test(app = chosen_result_reaches_its_route_app)]
async fn chosen_result_reaches_its_route(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().chosen_inline_result("a1", "cats").await.assert_ok();

    telegram.assert_sent("sendMessage", |params| params["text"] == "a1:cats");
    telegram.assert_sent_times("sendMessage", 1);
}

fn chosen_result_without_its_route_keeps_going_to_the_fallback_app() -> Application {
    with_routes(|bot| {
        bot.inline_query(cats);
        bot.fallback(fallback);
    })
}

#[laravel::test(app = chosen_result_without_its_route_keeps_going_to_the_fallback_app)]
async fn chosen_result_without_its_route_keeps_going_to_the_fallback(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().chosen_inline_result("a1", "cats").await.assert_ok();

    telegram.assert_sent("sendMessage", |params| params["text"] == "fallback");
}

fn inline_never_reaches_conversations_app() -> Application {
    with_routes(|bot| {
        bot.conversation::<Signup>();
        bot.command("signup", signup);
        bot.inline_query(cats);
        bot.chosen_inline_result(chosen);
    })
}

#[laravel::test(app = inline_never_reaches_conversations_app)]
async fn inline_never_reaches_conversations(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await.assert_ok();
    app.telegram().inline_query("cats").await.assert_ok();
    app.telegram().chosen_inline_result("a1", "cats").await.assert_ok();

    telegram.assert_answered_inline(|params| params["results"][0]["title"] == "Cats");
    telegram.assert_sent_times("sendMessage", 2);
    assert!(app.telegram().conversation::<Signup>().await.is_some());
}
