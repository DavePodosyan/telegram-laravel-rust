use std::future::IntoFuture;

use frankenstein::AsyncTelegramApi;
use frankenstein::methods::SendInvoiceParams;
use frankenstein::payments::LabeledPrice;
use frankenstein::types::{ChatId, Message, ReplyMarkup};

use super::payload::{Payload, encode_payload};
use crate::client::Client;
use crate::errors::into_laravel;
use crate::reply::{BoxFuture, IntoReplyMarkup};

/// The currency of Telegram Stars.
pub(crate) const STARS: &str = "XTR";

/// A `sendInvoice` priced in Telegram Stars, sent when awaited.
#[must_use = "an invoice is sent only when awaited"]
pub struct InvoiceBuilder {
    client: Client,
    chat_id: laravel::Result<ChatId>,
    topic_id: Option<i32>,
    title: String,
    description: String,
    payload: laravel::Result<String>,
    stars: u32,
    photo: Option<String>,
    keyboard: Option<laravel::Result<ReplyMarkup>>,
}

impl InvoiceBuilder {
    pub(crate) fn new(
        client: Client,
        chat_id: laravel::Result<ChatId>,
        topic_id: Option<i32>,
        title: String,
        description: String,
        payload: &impl Payload,
        stars: u32,
    ) -> Self {
        Self {
            client,
            chat_id,
            topic_id,
            title,
            description,
            payload: encode_payload(payload),
            stars,
            photo: None,
            keyboard: None,
        }
    }

    /// Shows the picture at `url` on the invoice.
    pub fn photo(mut self, url: impl Into<String>) -> Self {
        self.photo = Some(url.into());
        self
    }

    /// Sends an inline keyboard under the invoice, which Telegram puts its pay button on top of.
    /// Awaiting fails before anything is sent when `markup` can't be built or isn't an inline keyboard.
    pub fn keyboard(mut self, markup: impl IntoReplyMarkup) -> Self {
        self.keyboard = Some(markup.into_reply_markup());
        self
    }
}

impl IntoFuture for InvoiceBuilder {
    type Output = laravel::Result<Message>;
    type IntoFuture = BoxFuture<Message>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let payload = self.payload?;
            let reply_markup = match self.keyboard.transpose()? {
                None => None,
                Some(ReplyMarkup::InlineKeyboardMarkup(markup)) => Some(markup),
                Some(_) => {
                    return Err(laravel::abort_with(
                        500,
                        "An invoice's keyboard must be an inline keyboard. Build one with Keyboard or InlineKeyboardMarkup.",
                    ));
                }
            };
            let params = SendInvoiceParams::builder()
                .chat_id(self.chat_id?)
                .maybe_message_thread_id(self.topic_id)
                .title(self.title.clone())
                .description(self.description)
                .payload(payload)
                .provider_token("")
                .currency(STARS)
                .prices(vec![price(self.title, self.stars)])
                .maybe_photo_url(self.photo)
                .maybe_reply_markup(reply_markup)
                .build();
            let response = self.client.send_invoice(&params).await.map_err(into_laravel)?;

            Ok(response.result)
        })
    }
}

/// The single price of a Stars invoice, labelled with its title.
pub(crate) fn price(label: String, stars: u32) -> LabeledPrice {
    LabeledPrice::builder().label(label).amount(stars).build()
}
