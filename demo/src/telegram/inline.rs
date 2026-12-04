use telegram_laravel::prelude::*;

/// Answers `@yourbot text` with two articles that echo the text.
pub async fn search(ctx: Context) -> laravel::Result<()> {
    let query = ctx.inline_query().unwrap_or_default();

    // Telegram rejects empty titles and messages, and sends "" as soon as someone types `@bot `.
    if query.is_empty() {
        return ctx.answer_inline(Vec::<InlineResult>::new()).await;
    }

    let results = [
        InlineResult::article("shout", query.to_uppercase(), query.to_uppercase()).description("Send it loudly"),
        InlineResult::article("whisper", query.to_lowercase(), query.to_lowercase()).description("Send it quietly"),
    ];

    ctx.answer_inline(results).cache_time(60).await
}
