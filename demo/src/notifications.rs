use laravel::notification;
use laravel::notification::Receives;
use telegram_laravel::api::types::ChatId;
use telegram_laravel::prelude::*;
use telegram_laravel::{TelegramChannel, TelegramMessage};

use crate::telegram::commands::Ping;

/// A chat that receives announcements.
pub struct Subscriber {
    pub chat_id: i64,
}

impl Receives<TelegramChannel> for Subscriber {
    fn route(&self) -> Option<ChatId> {
        Some(ChatId::from(self.chat_id))
    }
}

/// A text sent to a chat, with a button to ping the bot back.
pub struct Announcement {
    pub text: String,
}

#[notification]
impl Announcement {
    #[via(TelegramChannel)]
    fn telegram(&self, _subscriber: &Subscriber) -> TelegramMessage {
        TelegramMessage::text(self.text.clone()).keyboard(Keyboard::new().row([Button::data("Ping", Ping)]))
    }
}
