mod common;

use common::configure;
use serde::{Deserialize, Serialize};
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, Conversation, Flow, Membership, TelegramServiceProvider};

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

async fn changed(ctx: Context, change: Membership) -> laravel::Result<()> {
    ctx.reply(format!("{change:?}")).await?;

    Ok(())
}

async fn update(ctx: Context) -> laravel::Result<()> {
    ctx.reply("update").await?;

    Ok(())
}

async fn fallback(ctx: Context) -> laravel::Result<()> {
    ctx.reply("fallback").await?;

    Ok(())
}

fn with_routes(routes: fn(&mut Bot)) -> Application {
    configure(TelegramServiceProvider::routes(routes)).create()
}

fn membership() -> Application {
    with_routes(|bot| {
        bot.membership(changed);
    })
}

fn everything() -> Application {
    with_routes(|bot| {
        bot.membership(changed);
        bot.update(update);
        bot.fallback(fallback);
    })
}

fn unmatched() -> Application {
    with_routes(|bot| {
        bot.membership(changed).when(|_| false);
        bot.update(update);
        bot.fallback(fallback);
    })
}

fn without_membership() -> Application {
    with_routes(|bot| {
        bot.update(update);
        bot.fallback(fallback);
    })
}

fn conversing() -> Application {
    with_routes(|bot| {
        bot.conversation::<Signup>();
        bot.command("signup", signup);
        bot.membership(changed);
    })
}

#[laravel::test(app = membership)]
async fn blocked_and_unblocked_reach_the_handler(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().membership(Membership::Blocked).await.assert_ok();
    app.telegram().membership(Membership::Unblocked).await.assert_ok();

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].params["text"], "Blocked");
    assert_eq!(sent[1].params["text"], "Unblocked");
    assert!(sent.iter().all(|call| call.params["chat_id"] == 1001));
}

#[laravel::test(app = membership)]
async fn added_and_removed_in_a_group(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().membership(Membership::Added).await.assert_ok();
    app.telegram()
        .chat(-5)
        .membership(Membership::Removed)
        .await
        .assert_ok();
    app.telegram().membership(Membership::Changed).await.assert_ok();

    let sent = telegram.sent("sendMessage");
    let seen: Vec<_> = sent
        .iter()
        .map(|call| {
            (
                call.params["chat_id"].as_i64().unwrap(),
                call.params["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (-1_001_000_000_001, "Added"),
            (-5, "Removed"),
            (-1_001_000_000_001, "Changed")
        ]
    );
}

#[laravel::test(app = everything)]
async fn membership_skips_update_and_fallback_when_routed(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().membership(Membership::Blocked).await.assert_ok();

    telegram.assert_sent_times("sendMessage", 1);
    telegram.assert_sent("sendMessage", |p| p["text"] == "Blocked");

    app.telegram().text("hi").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "update");
}

#[laravel::test(app = unmatched)]
async fn unmatched_membership_is_ignored(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().membership(Membership::Blocked).await.assert_ok();

    telegram.assert_nothing_sent();
}

#[laravel::test(app = without_membership)]
async fn without_membership_route_update_still_sees_it(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().membership(Membership::Blocked).await.assert_ok();

    telegram.assert_sent_times("sendMessage", 1);
    telegram.assert_sent("sendMessage", |p| p["text"] == "update");
}

#[laravel::test(app = conversing)]
async fn membership_does_not_reach_conversations(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await.assert_ok();
    app.telegram().membership(Membership::Blocked).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "Blocked");
    assert!(app.telegram().conversation::<Signup>().await.is_some());

    app.telegram().text("Ada").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "Hello");
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}
