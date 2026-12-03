# Files

People send photos, documents, voice notes and more. `ctx.file()` finds the file in the message and `ctx.download()` fetches its bytes.

## Finding the file

```rust
use telegram_laravel::prelude::*;

async fn receive(ctx: Context) -> laravel::Result<()> {
    if let Some(file) = ctx.file() {
        // file.id, file.unique_id, file.size and file.kind
    }

    Ok(())
}
```

`ctx.file()` is `None` when the message carries no file. `kind` is a `FileKind`: `Photo`, `Document`, `Video`, `Audio`, `Voice`, `VideoNote`, `Animation` or `Sticker`. A photo arrives in several sizes, and `ctx.file()` picks the largest.

## Downloading

```rust
use laravel::storage;

let bytes = ctx.download(&file.id).await?;
storage::put(format!("uploads/{}", file.unique_id), bytes).await?;
```

`ctx.download(file_id)` asks Telegram where the file is, then fetches it. It works anywhere with a `Client` too: `telegram.bot("default").download(file_id)`. The bytes land in memory, so write them to the framework's storage soon after.

The download address contains the bot token, so it's never put in an error message or a log. A failed download reads like any other Telegram error. When the file server itself refuses, the error says `Telegram couldn't serve the file (HTTP N).` with the server's status; it carries code 0, as the package's own errors do, so a `403` there doesn't make `is_unreachable()` true. When Telegram returns no download path, the file's link may have expired: download it again.

## The 20 MB limit

The Bot API lets a bot download files up to 20 MB. A larger file fails before any download starts, with the file's size in the message. Telegram has no way around the limit for a bot using the public Bot API.

## Uploading

To send a file, use frankenstein's `InputFile` with the usual send methods, such as `send_document`. See [sending messages](sending.md).

## Testing

Register a file's bytes on the fake under an id, then send a message carrying that id. The handler's `ctx.download` gets the registered bytes. For a route that replies with the size of a photo it downloads:

```rust
async fn receive(ctx: Context) -> laravel::Result<()> {
    if let Some(file) = ctx.file() {
        let bytes = ctx.download(&file.id).await?;
        ctx.reply(format!("Got {} bytes.", bytes.len())).await?;
    }

    Ok(())
}
```

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn photos_are_downloaded(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.file("photo-1", b"hello".to_vec());

    app.telegram()
        .update(json!({
            "message": {
                "message_id": 1,
                "date": 1_700_000_000,
                "chat": {"id": 1001, "type": "private"},
                "from": {"id": 1001, "is_bot": false, "first_name": "Test"},
                "photo": [{"file_id": "photo-1", "file_unique_id": "u1", "width": 90, "height": 90}],
            }
        }))
        .await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Got 5 bytes.");
}
```

Unknown ids fail with Telegram's `Bad Request: invalid file_id`. To make a file look too big, use `telegram.respond("getFile", ...)` with a large `file_size`. Downloads are recorded through their `getFile` call, so `telegram.assert_sent("getFile", ...)` works.
