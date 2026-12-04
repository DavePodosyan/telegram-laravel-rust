use std::future::IntoFuture;

use frankenstein::inline_mode::{
    InlineQueryResult, InlineQueryResultArticle, InlineQueryResultCachedPhoto, InlineQueryResultPhoto,
    InlineQueryResultsButton, InputMessageContent, InputTextMessageContent,
};
use frankenstein::methods::AnswerInlineQueryParams;
use frankenstein::response::MethodResponse;
use frankenstein::updates::UpdateContent;

use crate::Context;
use crate::errors::into_laravel;
use crate::keyboard::Keyboard;
use crate::pipeline::Outcome;
use crate::reply::BoxFuture;
use crate::router::Bot;
use crate::webhook::run_guarded;

/// One result of an inline query, for [`ctx.answer_inline(..)`](Context::answer_inline).
///
/// For a kind it doesn't build, pass any frankenstein `InlineQueryResult` instead.
///
/// ```
/// # use telegram_laravel::InlineResult;
/// let result = InlineResult::article("cats", "Cats", "Cats are great").description("All about cats");
/// ```
#[derive(Clone)]
#[must_use]
pub struct InlineResult {
    id: String,
    content: Content,
    description: Option<String>,
    keyboard: Option<Keyboard>,
}

#[derive(Clone)]
enum Content {
    Article { title: String, text: String },
    Photo { url: String, thumbnail_url: String },
    CachedPhoto { file_id: String },
}

impl InlineResult {
    /// An article that sends `text` as a message when picked.
    pub fn article(id: impl Into<String>, title: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new(
            id,
            Content::Article {
                title: title.into(),
                text: text.into(),
            },
        )
    }

    /// A photo at `photo_url`, previewed by the image at `thumbnail_url`. Both must be public URLs.
    pub fn photo(id: impl Into<String>, photo_url: impl Into<String>, thumbnail_url: impl Into<String>) -> Self {
        Self::new(
            id,
            Content::Photo {
                url: photo_url.into(),
                thumbnail_url: thumbnail_url.into(),
            },
        )
    }

    /// A photo Telegram already has, by its `file_id`.
    pub fn cached_photo(id: impl Into<String>, file_id: impl Into<String>) -> Self {
        Self::new(
            id,
            Content::CachedPhoto {
                file_id: file_id.into(),
            },
        )
    }

    fn new(id: impl Into<String>, content: Content) -> Self {
        Self {
            id: id.into(),
            content,
            description: None,
            keyboard: None,
        }
    }

    /// The line under the title in the list of results.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Buttons under the message that picking the result sends.
    pub fn keyboard(mut self, keyboard: Keyboard) -> Self {
        self.keyboard = Some(keyboard);
        self
    }
}

/// # Panics
///
/// Panics when the result's keyboard has a button whose data can't be encoded, with the reason.
/// Inside a handler that becomes the handler's error.
impl From<InlineResult> for InlineQueryResult {
    fn from(result: InlineResult) -> Self {
        let keyboard = result
            .keyboard
            .map(Keyboard::into_inline)
            .transpose()
            .unwrap_or_else(|error| panic!("Can't build the inline result's keyboard: {error}"));
        let id = result.id;

        match result.content {
            Content::Article { title, text } => InlineQueryResultArticle::builder()
                .id(id)
                .title(title)
                .input_message_content(InputMessageContent::Text(
                    InputTextMessageContent::builder().message_text(text).build(),
                ))
                .maybe_description(result.description)
                .maybe_reply_markup(keyboard)
                .build()
                .into(),
            Content::Photo { url, thumbnail_url } => InlineQueryResultPhoto::builder()
                .id(id)
                .photo_url(url)
                .thumbnail_url(thumbnail_url)
                .maybe_description(result.description)
                .maybe_reply_markup(keyboard)
                .build()
                .into(),
            Content::CachedPhoto { file_id } => InlineQueryResultCachedPhoto::builder()
                .id(id)
                .photo_file_id(file_id)
                .maybe_description(result.description)
                .maybe_reply_markup(keyboard)
                .build()
                .into(),
        }
    }
}

/// An `answerInlineQuery` for the update's inline query, sent at once when awaited.
#[must_use = "an inline query is answered only when awaited"]
pub struct InlineAnswerBuilder {
    ctx: Context,
    results: Vec<InlineQueryResult>,
    cache_time: Option<u32>,
    personal: bool,
    next_offset: Option<String>,
    button: Option<InlineQueryResultsButton>,
}

impl InlineAnswerBuilder {
    pub(crate) fn new(ctx: Context, results: Vec<InlineQueryResult>) -> Self {
        Self {
            ctx,
            results,
            cache_time: None,
            personal: false,
            next_offset: None,
            button: None,
        }
    }

    /// How many seconds Telegram may reuse this answer for the same query. Telegram's default is 300.
    pub fn cache_time(mut self, seconds: u32) -> Self {
        self.cache_time = Some(seconds);
        self
    }

    /// Makes the answer specific to this person, so Telegram doesn't reuse it for others.
    pub fn personal(mut self) -> Self {
        self.personal = true;
        self
    }

    /// The offset Telegram sends back, in [`ctx.inline_offset()`](Context::inline_offset), when
    /// the person scrolls to the end of the results. Leave it out when there are no more pages.
    pub fn next_offset(mut self, offset: impl Into<String>) -> Self {
        self.next_offset = Some(offset.into());
        self
    }

    /// Shows a button above the results that opens the bot's chat with `/start <start_parameter>`.
    pub fn button(mut self, text: impl Into<String>, start_parameter: impl Into<String>) -> Self {
        self.button = Some(
            InlineQueryResultsButton::builder()
                .text(text)
                .start_parameter(start_parameter)
                .build(),
        );
        self
    }
}

impl IntoFuture for InlineAnswerBuilder {
    type Output = laravel::Result<()>;
    type IntoFuture = BoxFuture<()>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let UpdateContent::InlineQuery(query) = &self.ctx.update().content else {
                return Err(self.ctx.missing("isn't an inline query", "ctx.answer_inline(..)"));
            };
            let params = AnswerInlineQueryParams::builder()
                .inline_query_id(query.id.clone())
                .results(self.results)
                .maybe_cache_time(self.cache_time)
                .maybe_is_personal(self.personal.then_some(true))
                .maybe_next_offset(self.next_offset)
                .maybe_button(self.button)
                .build();

            self.ctx
                .api()
                .request_urgently::<_, MethodResponse<bool>>("answerInlineQuery", &params)
                .await
                .map(drop)
                .map_err(into_laravel)
        })
    }
}

/// Runs the bot's inline query or chosen result route for such an update, or returns `None` for
/// any other update or a bot without routes of that kind. An update no route matches is ignored.
pub(crate) async fn handle(bot: &Bot, ctx: &Context) -> Option<Outcome> {
    let chosen = match &ctx.update().content {
        UpdateContent::InlineQuery(_) => false,
        UpdateContent::ChosenInlineResult(_) => true,
        _ => return None,
    };

    if !bot.has_inline_routes(chosen) {
        return None;
    }

    let Some(matched) = bot.find_inline(ctx) else {
        tracing::debug!(
            bot = ctx.bot_name(),
            "A Telegram {} reached no route for it",
            if chosen { "chosen inline result" } else { "inline query" }
        );

        return Some(Outcome::Handled);
    };

    Some(Outcome::from_result(
        run_guarded(&matched.middleware, matched.handler, ctx.clone()).await,
    ))
}
