use laravel::console::{Console, command};
use laravel::notification;

use crate::notifications::{Announcement, Subscriber};

/// Send an announcement to a Telegram chat.
#[command("demo:announce")]
async fn announce(
    /// The ID of the chat to announce to.
    chat_id: i64,
    /// The announcement text.
    text: String,
    console: &mut Console,
) -> laravel::Result<()> {
    notification::to(&Subscriber { chat_id })
        .send(Announcement { text })
        .await?;

    console.success(format!("Announced to chat {chat_id}."));

    Ok(())
}
