# Inline mode

In inline mode a person types `@yourbot cats` in any chat, and Telegram shows a list of results above the keyboard. Picking one sends it into that chat. `bot.inline_query(h)` answers the query, and `bot.chosen_inline_result(h)` hears about the pick.

## Enabling it

Inline mode is off until you turn it on in BotFather:

- `/setinline` turns on inline queries and sets the placeholder text people see after `@yourbot`.
- `/setinlinefeedback` makes Telegram send a chosen inline result update when a person picks a result. Without it, `bot.chosen_inline_result(..)` never runs. Set it to `100%` to hear about every pick.

## Answering a query

```rust
use telegram_laravel::prelude::*;

pub fn routes(bot: &mut Bot) {
    bot.inline_query(search);
}

async fn search(ctx: Context) -> laravel::Result<()> {
    let query = ctx.inline_query().unwrap_or_default();

    if query.is_empty() {
        return ctx.answer_inline(Vec::<InlineResult>::new()).await;
    }

    let results = articles::matching(query).await?.into_iter().map(|article| {
        InlineResult::article(article.id.to_string(), article.title, article.summary)
            .description("Tap to send")
    });

    ctx.answer_inline(results).cache_time(60).await
}
```

`ctx.inline_query()` is the text after `@yourbot`, empty when the person hasn't typed yet. Answer an empty query with no results, as above: Telegram rejects articles with an empty title or message text. `ctx.answer_inline(..)` takes any iterator of results and answers when awaited. Answer within a few seconds: the answer is sent at once, skipping the pacing waits and 429 retries a normal call gets, because it is worthless late.

| Answer option | Effect |
| --- | --- |
| `.cache_time(seconds)` | How long Telegram may reuse the answer for the same query. Telegram's default is 300. |
| `.personal()` | Makes the answer specific to this person, so Telegram doesn't reuse it for others. |
| `.next_offset(offset)` | The offset to ask for the next page with. See [paging](#paging). |
| `.button(text, start_parameter)` | A button above the results that opens the bot's chat with `/start <start_parameter>`, such as for signing in. |

## Results

| Result | Sends, when picked |
| --- | --- |
| `InlineResult::article(id, title, text)` | `text` as a message. |
| `InlineResult::photo(id, photo_url, thumbnail_url)` | The photo at a public URL, previewed by the thumbnail. |
| `InlineResult::cached_photo(id, file_id)` | A photo Telegram already has. |

Each takes `.description(..)`, the line under its title, and `.keyboard(Keyboard)`, the buttons under the message that gets sent. A button whose data can't be encoded panics when the result is converted for the answer, which fails the handler with the reason.

An `id` is up to 64 bytes and comes back in [chosen results](#chosen-results). Telegram allows 50 results per answer.

`answer_inline` also takes any frankenstein `InlineQueryResult`, for the kinds `InlineResult` doesn't build, such as a location or a GIF:

```rust
use telegram_laravel::api::inline_mode::{InlineQueryResult, InlineQueryResultLocation};

let place = InlineQueryResultLocation::builder()
    .id("hq")
    .latitude(40.18)
    .longitude(44.51)
    .title("Our office")
    .build();

ctx.answer_inline([InlineQueryResult::from(place)]).await?;
```

## Paging

Telegram shows up to 50 results at a time. To offer more, set `.next_offset(..)`. When the person scrolls to the end, Telegram sends the same query again, and `ctx.inline_offset()` holds the offset you set. It is empty on the first page.

```rust
let page: usize = ctx.inline_offset().and_then(|offset| offset.parse().ok()).unwrap_or(0);
let (results, more) = articles::page(ctx.inline_query().unwrap_or_default(), page).await?;

ctx.answer_inline(results).next_offset(more.then(|| (page + 1).to_string()).unwrap_or_default()).await
```

An empty `next_offset` says there are no more pages, as leaving it out does.

## Chosen results

```rust
bot.chosen_inline_result(picked);

async fn picked(ctx: Context) -> laravel::Result<()> {
    if let Some(chosen) = ctx.chosen_inline_result() {
        // chosen.result_id, chosen.query, chosen.from and chosen.inline_message_id
    }

    Ok(())
}
```

`ctx.chosen_inline_result()` is Telegram's `ChosenInlineResult`. Its `result_id` is the `id` you gave the result. Telegram sends it only with `/setinlinefeedback` on, and there is no chat to reply in.

## Where inline updates go

- A bot with an `inline_query` route sends inline queries to its inline query routes only, before menus and conversations. `update` routes and the fallback no longer see them, and a query no route matches, such as one `.when(..)` rejects, gets no answer and is logged at debug level.
- A bot with a `chosen_inline_result` route does the same for chosen results.
- A bot without those routes keeps the old behaviour: `update` routes and the fallback see these updates.
- Inline updates never reach [conversations](conversations.md), so they don't end one, and `.ends_conversation()` has no effect.
- [Middleware](middleware.md) runs around these routes like any other.

## Testing

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn answers_inline_queries(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("cats").offset("10").await.assert_ok();

    telegram.assert_answered_inline(|params| params["results"][0]["title"] == "Cats");
}
```

`inline_query(text)` sends the query, `offset(..)` sets its offset (empty by default), and `chosen_inline_result(id, query)` sends a pick. `assert_answered_inline` checks the `answerInlineQuery` params, such as `inline_query_id`, `results`, `cache_time`, `is_personal`, `next_offset` and `button`. `assert_not_answered_inline()` checks that none was sent. Both work on `telegram.bot("name")` too. See [testing](testing.md).
