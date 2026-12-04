use std::time::Duration;

use laravel::cache;
use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

/// What `/buy` sells.
#[derive(Serialize, Deserialize)]
pub enum Purchase {
    /// A 1 Star test purchase.
    Test,
}

impl Payload for Purchase {
    const PREFIX: &'static str = "buy";
}

const CHARGE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

fn last_charge_key(user_id: u64) -> String {
    format!("demo:last-charge:{user_id}")
}

/// `/buy`: sends an invoice for a 1 Star test purchase.
pub async fn buy(ctx: Context) -> laravel::Result<()> {
    ctx.invoice(
        "Test purchase",
        "A 1 ⭐ test of Telegram Stars payments",
        &Purchase::Test,
        1,
    )
    .await?;

    Ok(())
}

/// Checks a `/buy` invoice before Telegram charges it. There's no stock to run out of, so it
/// approves every one.
pub async fn approve(_ctx: Context, _: Purchase) -> laravel::Result<()> {
    Ok(())
}

/// Runs once Telegram has charged the person: remembers the charge, so `/refund` can give the
/// Star back, and thanks them.
pub async fn paid(ctx: Context, _: Purchase) -> laravel::Result<()> {
    let charge_id = ctx.payment()?.telegram_payment_charge_id.clone();
    cache::put(&last_charge_key(ctx.from()?.id), charge_id, CHARGE_TTL).await?;

    ctx.reply("Thanks! Payment received.").await?;

    Ok(())
}

/// `/refund`: refunds the person's last payment, or says there's nothing to refund.
pub async fn refund(ctx: Context, telegram: Inject<Telegram>) -> laravel::Result<()> {
    let user_id = ctx.from()?.id;

    let Some(charge_id) = cache::get::<String>(&last_charge_key(user_id)).await? else {
        ctx.reply("Nothing to refund.").await?;

        return Ok(());
    };

    telegram.refund(user_id, &charge_id).await?;
    cache::forget(&last_charge_key(user_id)).await?;
    ctx.reply("Refunded.").await?;

    Ok(())
}

/// `/paysupport`: the payment help Telegram requires bots that take payments to offer.
pub async fn paysupport(ctx: Context) -> laravel::Result<()> {
    ctx.reply("For payment help, message the bot's owner.").await?;

    Ok(())
}
