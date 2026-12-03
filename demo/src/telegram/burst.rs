use laravel::queue::{self, Queueable, job};
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendMessageParams;
use telegram_laravel::prelude::*;

/// How many messages `/burst` sends.
pub const BURST: u32 = 40;

/// Sends [`BURST`] numbered messages to the chat, more than Telegram lets a bot send to one
/// person at once, so they arrive paced to its flood limits.
///
/// The messages are queued jobs, so they need a real queue, such as `QUEUE_CONNECTION=database`,
/// and a running worker, which `laravel dev` starts. On the `sync` connection each job of the
/// chain runs inside the one before it, and the chain overflows the stack.
pub async fn burst(ctx: Context) -> laravel::Result<()> {
    let chat_id = ctx.chat_id()?;

    queue::chain((1..=BURST).map(|number| BurstMessage { chat_id, number })).await?;

    Ok(())
}

/// One numbered message of a burst.
///
/// The burst's messages are a chain, so they arrive in order. A message that would exceed the
/// chat's limit goes back on the queue, pausing the chain, until the limit allows it. A message
/// that fails for good ends the burst, except when the person blocked the bot or is gone: that
/// message succeeds without sending, and so does each one after it.
#[derive(Queueable)]
pub struct BurstMessage {
    pub chat_id: i64,
    pub number: u32,
}

#[job(retry_for = 10.minutes(), max_errors = 3)]
impl BurstMessage {
    async fn handle(self, telegram: Inject<Telegram>) -> laravel::Result<()> {
        telegram.pace(self.chat_id).await??;

        let params = SendMessageParams::builder()
            .chat_id(self.chat_id)
            .text(format!("Message {} of {BURST}", self.number))
            .build();
        match telegram.send_message(&params).await {
            Ok(_) => Ok(()),
            // Blocked or gone. A chain only stops when a job fails, which would report it, so the
            // rest of the chain runs on: each later message gets its own quick 403 and is skipped.
            Err(error) if error.is_unreachable() => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}
