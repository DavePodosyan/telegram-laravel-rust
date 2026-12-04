use telegram_laravel::FileKind;
use telegram_laravel::prelude::*;

/// Downloads a photo or document the person sends and says how big it was.
pub async fn received(ctx: Context) -> laravel::Result<()> {
    let Some(file) = ctx.file() else {
        return Ok(());
    };

    let bytes = ctx.download(&file.id).await?;
    let kind = match file.kind {
        FileKind::Photo => "photo",
        _ => "document",
    };
    ctx.reply(format!("Got a {kind} of {} bytes.", bytes.len())).await?;

    Ok(())
}

/// Sends a photo from a public URL with a caption.
pub async fn photo(ctx: Context) -> laravel::Result<()> {
    ctx.reply_photo("https://upload.wikimedia.org/wikipedia/commons/4/4d/Cat_November_2010-1a.jpg")
        .caption("A cat, from Wikimedia Commons.")
        .await?;

    Ok(())
}
