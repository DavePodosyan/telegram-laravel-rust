mod common;

use std::sync::Mutex;

use common::configure;
use serde::{Deserialize, Serialize};
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::{EditMessageReplyMarkupParams, SendMessageParams};
use telegram_laravel::api::types::MaybeInaccessibleMessage;
use telegram_laravel::api::updates::UpdateContent;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{
    Bot, Button, CallbackData, Context, Conversation, Ended, Flow, IntoReplyMarkup, Keyboard, TelegramServiceProvider,
};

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

#[derive(Debug, Serialize, Deserialize)]
struct Vote {
    poll: u32,
    choice: Choice,
}

#[derive(Debug, Serialize, Deserialize)]
enum Choice {
    Yes,
    No,
}

impl CallbackData for Vote {
    const PREFIX: &'static str = "vote";
}

#[derive(Serialize, Deserialize)]
struct Ballot {
    poll: u32,
}

impl CallbackData for Ballot {
    const PREFIX: &'static str = "vote";
}

#[derive(Serialize, Deserialize)]
struct Note {
    text: String,
}

impl CallbackData for Note {
    const PREFIX: &'static str = "note";
}

fn vote_yes() -> Vote {
    Vote {
        poll: 7,
        choice: Choice::Yes,
    }
}

fn vote_no() -> Vote {
    Vote {
        poll: 7,
        choice: Choice::No,
    }
}

fn poll_keyboard() -> Keyboard {
    Keyboard::new().row([
        Button::data("Yes", vote_yes()),
        Button::url("Docs", "https://example.com"),
    ])
}

async fn poll(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Do you agree?").keyboard(poll_keyboard()).await?;

    Ok(())
}

async fn plain(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Plain.").await?;

    Ok(())
}

async fn oversized(ctx: Context) -> laravel::Result<()> {
    let note = Note { text: "x".repeat(80) };
    ctx.reply("Too big")
        .keyboard(Keyboard::new().row([Button::data("Note", note)]))
        .await?;

    Ok(())
}

async fn demo_buttons(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Raw")
        .keyboard(Keyboard::new().row([Button::raw("Go", "demo:go")]))
        .await?;

    Ok(())
}

async fn vote(ctx: Context) -> laravel::Result<()> {
    let vote = ctx.data::<Vote>()?;
    ctx.reply(format!("{} {:?}", vote.poll, vote.choice)).await?;

    Ok(())
}

async fn tapped_message(ctx: Context) -> laravel::Result<()> {
    let UpdateContent::CallbackQuery(query) = &ctx.update().content else {
        return Ok(());
    };
    let Some(MaybeInaccessibleMessage::Message(message)) = &query.message else {
        return Ok(());
    };

    Calls::push(format!("tapped {}", message.message_id)).await
}

async fn raw(ctx: Context) -> laravel::Result<()> {
    ctx.reply(format!("raw {}", ctx.callback_data().unwrap_or_default()))
        .await?;

    Ok(())
}

async fn fallback(ctx: Context) -> laravel::Result<()> {
    ctx.reply("fallback").await?;

    Ok(())
}

async fn data_of_a_message(ctx: Context) -> laravel::Result<()> {
    ctx.data::<Vote>()?;

    Ok(())
}

#[derive(Default, Serialize, Deserialize)]
struct Survey;

impl Conversation for Survey {
    const NAME: &'static str = "survey";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("Question?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, _: Context) -> laravel::Result<Flow> {
        Calls::push("survey handled").await?;

        Ok(Flow::Wait)
    }

    async fn ended(&mut self, _: Context, reason: Ended) -> laravel::Result<()> {
        Calls::push(format!("survey ended: {reason:?}")).await
    }
}

async fn survey(ctx: Context) -> laravel::Result<()> {
    ctx.start(Survey).await
}

fn routes(bot: &mut Bot) {
    bot.command("poll", poll);
    bot.command("plain", plain);
    bot.command("oversized", oversized);
    bot.command("demo", demo_buttons);
    bot.command("survey", survey);
    bot.command("data", data_of_a_message);
    bot.conversation::<Survey>();
    bot.callback_data::<Vote, _>(vote);
    bot.callback("demo:", raw);
    bot.fallback(fallback);
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

fn tapping(bot: &mut Bot) {
    bot.command("poll", poll);
    bot.command("plain", plain);
    bot.callback_data::<Vote, _>(tapped_message);
}

fn tap_app() -> Application {
    configure(TelegramServiceProvider::routes(tapping))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

fn duplicate(bot: &mut Bot) {
    bot.callback_data::<Vote, _>(vote);
    bot.callback_data::<Ballot, _>(vote);
}

fn duplicate_app() -> Application {
    configure(TelegramServiceProvider::routes(duplicate)).create()
}

#[laravel::test(app = app)]
async fn keyboards_send_typed_buttons(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/poll").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| {
        let row = &p["reply_markup"]["inline_keyboard"][0];

        row[0]["text"] == "Yes"
            && row[0]["callback_data"] == "vote:7:Yes"
            && row[1]["text"] == "Docs"
            && row[1]["url"] == "https://example.com"
    });
}

#[test]
fn keyboards_convert_to_inline_markup() {
    let markup = serde_json::to_value(
        Keyboard::new()
            .row([Button::data("Yes", vote_yes())])
            .row([Button::raw("Go", "demo:go")])
            .into_reply_markup()
            .unwrap(),
    )
    .unwrap();

    assert_eq!(markup["inline_keyboard"][0][0]["callback_data"], "vote:7:Yes");
    assert_eq!(markup["inline_keyboard"][1][0]["callback_data"], "demo:go");
}

#[laravel::test(app = app)]
async fn an_oversized_button_fails_before_sending(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/oversized").allow_errors().await.assert_ok();

    telegram.assert_not_sent("sendMessage");
}

#[laravel::test(app = app)]
#[should_panic(expected = "over Telegram's 64-byte limit")]
async fn an_oversized_button_reports_its_size(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/oversized").await;
}

#[laravel::test(app = app)]
async fn typed_routes_receive_the_value(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().tap(vote_yes()).await.assert_ok();
    app.telegram().tap(vote_no()).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "7 Yes");
    telegram.assert_sent("sendMessage", |p| p["text"] == "7 No");
}

#[laravel::test(app = app)]
async fn undecodable_data_falls_through(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().callback("vote:x").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "fallback");
    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn data_with_a_longer_prefix_isnt_typed(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().callback("votes:7:Yes").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "fallback");
}

#[laravel::test(app = app)]
async fn raw_prefix_routes_still_work(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/demo").await.assert_ok();
    app.telegram().callback("demo:go").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| {
        p["text"] == "Raw" && p["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "demo:go"
    });
    telegram.assert_sent("sendMessage", |p| p["text"] == "raw go");
}

#[laravel::test(app = duplicate_app)]
#[should_panic(
    expected = "The callback data prefix `vote` is used by both bot.callback_data::<buttons::Vote>(..) and bot.callback_data::<buttons::Ballot>(..) on this bot"
)]
async fn duplicate_prefixes_panic(_app: Application) {}

#[laravel::test(app = app)]
async fn typed_routes_interrupt_conversations(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/survey").await.assert_ok();
    app.telegram().tap(vote_yes()).await.assert_ok();

    assert_eq!(Calls::all().await, ["survey ended: Interrupted"]);
    assert!(app.telegram().conversation::<Survey>().await.is_none());
    telegram.assert_sent("sendMessage", |p| p["text"] == "7 Yes");
}

#[laravel::test(app = tap_app)]
async fn tap_targets_the_message_with_that_button(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/plain").await.assert_ok();
    app.telegram().text("/poll").await.assert_ok();
    app.telegram().text("/plain").await.assert_ok();
    app.telegram().tap(vote_yes()).await.assert_ok();

    assert_eq!(Calls::all().await, ["tapped 2"]);
}

#[laravel::test(app = tap_app)]
async fn tap_falls_back_to_the_latest_message_in_the_chat(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().tap(vote_yes()).await.assert_ok();
    app.telegram().text("/poll").await.assert_ok();
    app.telegram().text("/plain").await.assert_ok();
    app.telegram().tap(vote_no()).await.assert_ok();
    app.telegram().chat(-5).tap(vote_yes()).await.assert_ok();

    assert_eq!(Calls::all().await, ["tapped 1", "tapped 2", "tapped 1"]);
}

#[laravel::test(app = tap_app)]
async fn edits_keep_the_message_id_and_update_its_keyboard(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let sent = telegram
        .send_message(&SendMessageParams::builder().chat_id(1001).text("Pick").build())
        .await
        .unwrap()
        .result;
    telegram
        .send_message(&SendMessageParams::builder().chat_id(1001).text("Later").build())
        .await
        .unwrap();

    let markup = match Keyboard::new()
        .row([Button::data("No", vote_no())])
        .into_reply_markup()
        .unwrap()
    {
        telegram_laravel::api::types::ReplyMarkup::InlineKeyboardMarkup(markup) => markup,
        _ => unreachable!(),
    };
    let edited = telegram
        .edit_message_reply_markup(
            &EditMessageReplyMarkupParams::builder()
                .chat_id(1001)
                .message_id(sent.message_id)
                .reply_markup(markup)
                .build(),
        )
        .await
        .unwrap()
        .result;

    let edited = serde_json::to_value(edited).unwrap();
    assert_eq!(edited["message_id"], sent.message_id);
    assert_eq!(edited["text"], "Pick");

    app.telegram().tap(vote_no()).await.assert_ok();

    assert_eq!(Calls::all().await, [format!("tapped {}", sent.message_id)]);
}

#[laravel::test(app = app)]
#[should_panic(expected = "(`message`) has no callback data. Check ctx.update() before calling ctx.data()")]
async fn ctx_data_explains_wrong_updates(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/data").await;
}
