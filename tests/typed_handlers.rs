mod common;

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use common::configure;
use serde::{Deserialize, Serialize};
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, CallbackData, Context, Next, Payload, TelegramServiceProvider, decline};

#[derive(Serialize, Deserialize)]
struct Vote {
    poll: u32,
}

impl CallbackData for Vote {
    const PREFIX: &'static str = "vote";
}

#[derive(Serialize, Deserialize, Debug)]
enum Order {
    Pro,
}

impl Payload for Order {
    const PREFIX: &'static str = "order";
}

#[derive(Default)]
struct Counter(AtomicUsize);

async fn vote(ctx: Context, vote: Vote) -> laravel::Result<()> {
    ctx.reply(format!("poll {}", vote.poll)).await?;

    Ok(())
}

async fn counted_vote(ctx: Context, vote: Vote, counter: Inject<Counter>) -> laravel::Result<()> {
    let count = counter.0.fetch_add(1, SeqCst) + 1;
    ctx.reply(format!("poll {} vote {count}", vote.poll)).await?;

    Ok(())
}

async fn stop(_: Context, _: Next) -> laravel::Result<()> {
    Ok(())
}

async fn fallback(ctx: Context) -> laravel::Result<()> {
    ctx.reply("fallback").await?;

    Ok(())
}

async fn deliver(ctx: Context, order: Order) -> laravel::Result<()> {
    ctx.reply(format!("paid {order:?}")).await?;

    Ok(())
}

async fn refund(ctx: Context, order: Order) -> laravel::Result<()> {
    ctx.reply(format!("refunded {order:?}")).await?;

    Ok(())
}

async fn sold_out(_: Context, _: Order) -> laravel::Result<()> {
    Err(decline("Sold out"))
}

async fn approve(_: Context, _: Order) -> laravel::Result<()> {
    Ok(())
}

fn with_routes(routes: fn(&mut Bot)) -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_services(|app| {
            app.instance(Counter::default());
        })
        .create()
}

fn voting() -> Application {
    with_routes(|bot| {
        bot.callback_data(vote);
    })
}

fn counting() -> Application {
    with_routes(|bot| {
        bot.callback_data(counted_vote);
    })
}

fn guarded() -> Application {
    with_routes(|bot| {
        bot.middleware(stop).group(|bot| {
            bot.callback_data(vote);
        });
        bot.fallback(fallback);
    })
}

fn narrowed() -> Application {
    with_routes(|bot| {
        bot.callback_data(vote).when(|_| false);
        bot.fallback(fallback);
    })
}

fn paying() -> Application {
    with_routes(|bot| {
        bot.paid(deliver);
        bot.refunded(refund);
    })
}

fn declining() -> Application {
    with_routes(|bot| {
        bot.pre_checkout(sold_out);
    })
}

fn approving() -> Application {
    with_routes(|bot| {
        bot.pre_checkout(approve);
    })
}

#[laravel::test(app = voting)]
async fn callback_data_handler_receives_the_value(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().tap(Vote { poll: 7 }).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "poll 7");
}

#[laravel::test(app = counting)]
async fn typed_handler_receives_value_and_services(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().tap(Vote { poll: 7 }).await.assert_ok();
    app.telegram().tap(Vote { poll: 8 }).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "poll 7 vote 1");
    telegram.assert_sent("sendMessage", |p| p["text"] == "poll 8 vote 2");
}

#[laravel::test(app = guarded)]
async fn middleware_still_guards_typed_routes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().tap(Vote { poll: 7 }).await.assert_ok();

    telegram.assert_not_sent("sendMessage");
}

#[laravel::test(app = narrowed)]
async fn when_guard_still_narrows_typed_routes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().tap(Vote { poll: 7 }).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "fallback");
    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = paying)]
async fn paid_and_refunded_handlers_receive_the_payload(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().successful_payment(Order::Pro, 250).await.assert_ok();
    app.telegram().refunded_payment(Order::Pro, 250).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "paid Pro");
    telegram.assert_sent("sendMessage", |p| p["text"] == "refunded Pro");
}

#[laravel::test(app = declining)]
async fn typed_pre_checkout_can_decline(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();

    telegram.assert_declined("Sold out");
}

#[laravel::test(app = approving)]
async fn typed_pre_checkout_approves(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();

    telegram.assert_approved();
}
