use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use frankenstein::AsyncTelegramApi;
use frankenstein::client_reqwest::Bot as ReqwestBot;
use frankenstein::methods::{CreateInvoiceLinkParams, GetFileParams, RefundStarPaymentParams};
use frankenstein::response::{ErrorResponse, MethodResponse};
use frankenstein::types::{BotFullInfo, ChatId};
use laravel::rate_limit::TooManyAttempts;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::config::env_prefix;
use crate::errors::into_laravel;
use crate::media::{Media, MediaBuilder, MediaKind};
use crate::pacing::{self, Chat};
use crate::payments::invoice::{STARS, price};
use crate::payments::{InvoiceBuilder, Payload, encode_payload};
use crate::testing::fake::FakeState;

/// The largest file the Bot API lets a bot download.
const DOWNLOAD_LIMIT: u64 = 20 * 1024 * 1024;

/// One Bot API request on its way to Telegram.
#[derive(Clone)]
pub(crate) struct Call {
    pub method: String,
    pub params: Value,
    pub files: Vec<(String, PathBuf)>,
    /// Calls the package makes for itself, which the fake doesn't record.
    pub internal: bool,
    /// Calls worthless when late, sent without pacing waits or 429 retries, though still counted.
    pub urgent: bool,
}

/// Carries a [`Call`] to Telegram, or to the fake, and returns the full response object.
#[async_trait]
pub(crate) trait Transport: Send + Sync {
    async fn call(&self, bot: &str, call: Call) -> Result<Value, frankenstein::Error>;

    /// The bytes of the file at `file_path`, as `getFile` returned it.
    async fn download(&self, bot: &str, file_path: &str) -> Result<Vec<u8>, frankenstein::Error>;
}

pub(crate) struct HttpTransport {
    bot: ReqwestBot,
    /// Where files are served, `https://api.telegram.org/file/bot<token>`. It holds the token, so
    /// it stays out of every error.
    file_url: String,
}

impl HttpTransport {
    pub(crate) fn new(token: &str) -> Self {
        Self {
            bot: ReqwestBot::new(token),
            file_url: format!("https://api.telegram.org/file/bot{token}"),
        }
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn call(&self, _bot: &str, call: Call) -> Result<Value, frankenstein::Error> {
        let result = if call.files.is_empty() {
            self.bot.request(&call.method, Some(call.params)).await
        } else {
            let files = call
                .files
                .iter()
                .map(|(name, path)| (name.as_str(), path.clone()))
                .collect();

            self.bot.request_with_form_data(&call.method, call.params, files).await
        };

        // Request URLs carry the token, so they must never reach an error message or a log.
        result.map_err(|error| match error {
            frankenstein::Error::HttpReqwest(http) => frankenstein::Error::HttpReqwest(http.without_url()),
            error => error,
        })
    }

    async fn download(&self, _bot: &str, file_path: &str) -> Result<Vec<u8>, frankenstein::Error> {
        let url = format!("{}/{file_path}", self.file_url);

        let response = self
            .bot
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| frankenstein::Error::HttpReqwest(error.without_url()))?;
        let status = response.status();

        // Code 0 marks the error as the package's own: an HTTP 403 from the file server isn't
        // Telegram refusing the bot, so it mustn't read as `is_unreachable()`.
        if !status.is_success() {
            return Err(frankenstein::Error::Api(ErrorResponse {
                ok: false,
                description: format!("Telegram couldn't serve the file (HTTP {}).", status.as_u16()),
                error_code: 0,
                parameters: None,
            }));
        }

        let bytes = response
            .bytes()
            .await
            .map_err(|error| frankenstein::Error::HttpReqwest(error.without_url()))?;

        Ok(bytes.to_vec())
    }
}

/// Fails every call with `description`, for bots that can't be reached.
pub(crate) struct UnavailableTransport {
    description: String,
}

impl UnavailableTransport {
    pub(crate) fn new(description: String) -> Self {
        Self { description }
    }
}

#[async_trait]
impl Transport for UnavailableTransport {
    async fn call(&self, _bot: &str, _call: Call) -> Result<Value, frankenstein::Error> {
        Err(api_error(&self.description))
    }

    async fn download(&self, _bot: &str, _file_path: &str) -> Result<Vec<u8>, frankenstein::Error> {
        Err(api_error(&self.description))
    }
}

/// The text to show for a failed request: Telegram's description for API errors, not their `Debug` form.
pub(crate) fn describe(error: &frankenstein::Error) -> String {
    match error {
        frankenstein::Error::Api(response) => response.description.clone(),
        error => error.to_string(),
    }
}

/// `text` with anything shaped like a bot token, `123456:ABC…`, replaced by `<token>`, for
/// printing URLs that might carry one.
pub(crate) fn mask_token(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut masked = String::with_capacity(text.len());
    let mut copied = 0;
    let mut index = 0;

    while index < bytes.len() {
        let starts_number = bytes[index].is_ascii_digit() && (index == 0 || !bytes[index - 1].is_ascii_digit());

        if let Some(end) = starts_number.then(|| token_end(bytes, index)).flatten() {
            masked.push_str(&text[copied..index]);
            masked.push_str("<token>");
            copied = end;
            index = end;
        } else {
            index += 1;
        }
    }

    masked.push_str(&text[copied..]);
    masked
}

/// Where the token starting at `start` ends: digits, `:`, then at least 30 of `[A-Za-z0-9_-]`.
fn token_end(bytes: &[u8], start: usize) -> Option<usize> {
    let run = |from: usize, accept: fn(u8) -> bool| bytes[from..].iter().take_while(|byte| accept(**byte)).count();

    let colon = start + run(start, |byte| byte.is_ascii_digit());
    if bytes.get(colon) != Some(&b':') {
        return None;
    }

    let secret = run(colon + 1, |byte| {
        byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
    });

    (secret >= 30).then_some(colon + 1 + secret)
}

/// An error the package makes itself, such as a missing token. Code 0 keeps it from counting as
/// Telegram refusing a call.
pub(crate) fn api_error(description: &str) -> frankenstein::Error {
    frankenstein::Error::Api(ErrorResponse {
        ok: false,
        description: description.to_owned(),
        error_code: 0,
        parameters: None,
    })
}

/// One bot's Bot API client.
///
/// Every method of frankenstein's [`AsyncTelegramApi`] is available on it.
#[derive(Clone)]
pub struct Client {
    bot: String,
    transport: Arc<dyn Transport>,
    username: Arc<OnceCell<String>>,
    configured_username: Option<String>,
    pub(crate) fake: Option<Arc<FakeState>>,
    pub(crate) unregistered: Option<String>,
    /// Whether this client's transport paces calls to Telegram's flood limits.
    pub(crate) paced: bool,
    /// Whether this bot handles an update Telegram delivers twice once.
    pub(crate) dedupe: bool,
}

impl Client {
    pub(crate) fn new(
        bot: &str,
        transport: Arc<dyn Transport>,
        configured_username: Option<String>,
        fake: Option<Arc<FakeState>>,
        paced: bool,
    ) -> Self {
        Self {
            bot: bot.to_owned(),
            transport,
            username: Arc::default(),
            configured_username,
            fake,
            unregistered: None,
            paced,
            dedupe: false,
        }
    }

    pub fn bot_name(&self) -> &str {
        &self.bot
    }

    /// The bot's `@username`, from configuration or else one `getMe` call.
    pub async fn username(&self) -> laravel::Result<String> {
        if let Some(username) = &self.configured_username {
            return Ok(username.clone());
        }

        self.username.get_or_try_init(|| self.fetch_username()).await.cloned()
    }

    /// Whether a message to `chat_id` fits Telegram's flood limits now, without counting one.
    ///
    /// Calls wait for the limits on their own, up to the bot's `max_wait`. A queued job that would
    /// rather go back on the queue than wait checks first, and `??` releases it until the limit
    /// allows it:
    ///
    /// ```no_run
    /// # async fn handle(telegram: &telegram_laravel::Telegram) -> laravel::Result<()> {
    /// telegram.pace(42).await??;
    /// # Ok(()) }
    /// ```
    ///
    /// With pacing off, every chat fits.
    ///
    /// # Errors
    ///
    /// Fails when the cache store can't be read.
    pub async fn pace(&self, chat_id: impl Into<ChatId>) -> laravel::Result<Result<(), TooManyAttempts>> {
        if !self.paced {
            return Ok(Ok(()));
        }

        pacing::check(&self.bot, &Chat::from(chat_id.into()), true).await
    }

    /// Sends an invoice for `stars` Telegram Stars to `chat_id`.
    ///
    /// The `payload` comes back, decoded, with the pre-checkout query and the payment.
    pub fn invoice(
        &self,
        chat_id: impl Into<ChatId>,
        title: impl Into<String>,
        description: impl Into<String>,
        payload: &impl Payload,
        stars: u32,
    ) -> InvoiceBuilder {
        InvoiceBuilder::new(
            self.clone(),
            Ok(chat_id.into()),
            None,
            title.into(),
            description.into(),
            payload,
            stars,
        )
    }

    /// Sends a photo to `chat_id`.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn photo(&self, chat_id: impl Into<ChatId>, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(self.clone(), Ok(chat_id.into()), None, MediaKind::Photo, file.into())
    }

    /// Sends a document to `chat_id`.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn document(&self, chat_id: impl Into<ChatId>, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(self.clone(), Ok(chat_id.into()), None, MediaKind::Document, file.into())
    }

    /// Sends a video to `chat_id`.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn video(&self, chat_id: impl Into<ChatId>, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(self.clone(), Ok(chat_id.into()), None, MediaKind::Video, file.into())
    }

    /// Sends an audio file to `chat_id`.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn audio(&self, chat_id: impl Into<ChatId>, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(self.clone(), Ok(chat_id.into()), None, MediaKind::Audio, file.into())
    }

    /// Sends a voice note to `chat_id`.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn voice(&self, chat_id: impl Into<ChatId>, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(self.clone(), Ok(chat_id.into()), None, MediaKind::Voice, file.into())
    }

    /// Sends an animation to `chat_id`.
    ///
    /// `file` is a file ID or URL, a path to upload, or a received [`FileRef`](crate::FileRef).
    pub fn animation(&self, chat_id: impl Into<ChatId>, file: impl Into<Media>) -> MediaBuilder {
        MediaBuilder::new(
            self.clone(),
            Ok(chat_id.into()),
            None,
            MediaKind::Animation,
            file.into(),
        )
    }

    /// Creates a link that opens an invoice for `stars` Telegram Stars.
    pub async fn invoice_link(
        &self,
        title: impl Into<String>,
        description: impl Into<String>,
        payload: &impl Payload,
        stars: u32,
    ) -> laravel::Result<String> {
        let title = title.into();
        let params = CreateInvoiceLinkParams::builder()
            .title(title.clone())
            .description(description.into())
            .payload(encode_payload(payload)?)
            .provider_token("")
            .currency(STARS)
            .prices(vec![price(title, stars)])
            .build();

        Ok(self.create_invoice_link(&params).await.map_err(into_laravel)?.result)
    }

    /// Refunds the Stars payment with `charge_id`, its `telegram_payment_charge_id`, to `user_id`.
    pub async fn refund(&self, user_id: u64, charge_id: &str) -> laravel::Result<()> {
        let params = RefundStarPaymentParams::builder()
            .user_id(user_id)
            .telegram_payment_charge_id(charge_id)
            .build();
        self.refund_star_payment(&params).await.map_err(into_laravel)?;

        Ok(())
    }

    /// Downloads the file with `file_id`: Telegram's `getFile`, then the bytes.
    ///
    /// The Bot API serves files up to 20 MB, and a larger one fails before any download.
    pub async fn download(&self, file_id: &str) -> laravel::Result<Vec<u8>> {
        let file = self
            .get_file(&GetFileParams::builder().file_id(file_id).build())
            .await
            .map_err(into_laravel)?
            .result;

        if let Some(size) = file.file_size.filter(|size| *size > DOWNLOAD_LIMIT) {
            return Err(laravel::abort_with(
                413,
                format!(
                    "The Telegram file `{file_id}` is {} MB, over the Bot API's 20 MB download limit.",
                    size.div_ceil(1024 * 1024),
                ),
            ));
        }

        let path = file.file_path.ok_or_else(|| {
            laravel::abort_with(
                500,
                format!(
                    "Telegram returned no download path for the file `{file_id}`. Its download link may have expired; download it again to get a new one."
                ),
            )
        })?;

        self.transport.download(&self.bot, &path).await.map_err(into_laravel)
    }

    async fn fetch_username(&self) -> laravel::Result<String> {
        let call = Call {
            method: "getMe".to_owned(),
            params: Value::Object(Default::default()),
            files: Vec::new(),
            internal: true,
            urgent: false,
        };

        let response = self.transport.call(&self.bot, call).await.map_err(into_laravel)?;
        let me = serde_json::from_value::<MethodResponse<BotFullInfo>>(response)
            .map_err(|error| laravel::abort_with(500, error.to_string()))?;

        me.result.username.ok_or_else(|| {
            laravel::abort_with(
                500,
                format!(
                    "Telegram returned no username for the `{}` bot. Set {}USERNAME to name it yourself.",
                    self.bot,
                    env_prefix(&self.bot),
                ),
            )
        })
    }

    /// Calls `method` at once, without pacing waits or 429 retries, for an answer that is
    /// worthless late.
    pub(crate) async fn request_urgently<Params, Output>(
        &self,
        method: &str,
        params: &Params,
    ) -> Result<Output, frankenstein::Error>
    where
        Params: Serialize + fmt::Debug,
        Output: DeserializeOwned,
    {
        self.send(method, encode(params)?, Vec::new(), true).await
    }

    async fn send<Output: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
        files: Vec<(String, PathBuf)>,
        urgent: bool,
    ) -> Result<Output, frankenstein::Error> {
        let call = Call {
            method: method.to_owned(),
            params,
            files,
            internal: false,
            urgent,
        };
        let response = self.transport.call(&self.bot, call).await?;

        serde_json::from_value(response.clone()).map_err(|source| frankenstein::Error::JsonDecode {
            source,
            input: response.to_string(),
        })
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Client")
            .field("bot", &self.bot)
            .finish_non_exhaustive()
    }
}

fn encode<Params: Serialize + fmt::Debug>(params: &Params) -> Result<Value, frankenstein::Error> {
    serde_json::to_value(params).map_err(|source| frankenstein::Error::JsonEncode {
        source,
        input: format!("{params:?}"),
    })
}

#[async_trait]
impl AsyncTelegramApi for Client {
    type Error = frankenstein::Error;

    async fn request<Params, Output>(&self, method: &str, params: Option<Params>) -> Result<Output, Self::Error>
    where
        Params: Serialize + fmt::Debug + Send,
        Output: DeserializeOwned,
    {
        let params = match params {
            Some(params) => encode(&params)?,
            None => Value::Object(Default::default()),
        };

        self.send(method, params, Vec::new(), false).await
    }

    async fn request_with_form_data<Params, Output>(
        &self,
        method: &str,
        params: Params,
        files: Vec<(&str, PathBuf)>,
    ) -> Result<Output, Self::Error>
    where
        Params: Serialize + fmt::Debug + Send,
        Output: DeserializeOwned,
    {
        let files = files.into_iter().map(|(name, path)| (name.to_owned(), path)).collect();

        self.send(method, encode(&params)?, files, false).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TelegramError;

    const TOKEN: &str = "123456:ABCdefGHIjklMNOpqrSTUvwxYZ0123456789";

    #[tokio::test]
    async fn network_errors_leave_out_the_token() {
        let transport = HttpTransport {
            bot: ReqwestBot::new_url(format!("http://127.0.0.1:1/bot{TOKEN}")),
            file_url: format!("http://127.0.0.1:1/file/bot{TOKEN}"),
        };
        let call = Call {
            method: "getMe".to_owned(),
            params: Value::Object(Default::default()),
            files: Vec::new(),
            internal: false,
            urgent: false,
        };

        let error = transport.call("default", call).await.unwrap_err();

        assert!(matches!(error, frankenstein::Error::HttpReqwest(_)));
        assert!(!error.to_string().contains(TOKEN), "{error}");
        assert!(!format!("{error:?}").contains(TOKEN), "{error:?}");
        assert!(!laravel::Error::from(error).to_string().contains(TOKEN));
    }

    #[tokio::test]
    async fn download_errors_leave_out_the_token() {
        let transport = HttpTransport {
            bot: ReqwestBot::new_url(format!("http://127.0.0.1:1/bot{TOKEN}")),
            file_url: format!("http://127.0.0.1:1/file/bot{TOKEN}"),
        };

        let error = transport.download("default", "photos/file_1.jpg").await.unwrap_err();

        assert!(matches!(error, frankenstein::Error::HttpReqwest(_)));
        assert!(!error.to_string().contains(TOKEN), "{error}");
        assert!(!format!("{error:?}").contains(TOKEN), "{error:?}");
        assert!(!laravel::Error::from(error).to_string().contains(TOKEN));
    }

    /// Serves `response` once on a local port, returning the file URL that reaches it.
    async fn serve_once(response: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = socket.read(&mut request).await;
            socket.write_all(response.as_bytes()).await.unwrap();
        });

        format!("http://127.0.0.1:{port}/file/bot{TOKEN}")
    }

    fn transport_at(file_url: String) -> HttpTransport {
        HttpTransport {
            bot: ReqwestBot::new_url("http://127.0.0.1:1/unused"),
            file_url,
        }
    }

    #[tokio::test]
    async fn download_refusals_carry_the_status_and_leave_out_the_token() {
        let url = serve_once("HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;

        let error = transport_at(url).download("default", "photos/a.jpg").await.unwrap_err();

        let frankenstein::Error::Api(response) = &error else {
            panic!("expected an API error, got {error:?}");
        };
        assert_eq!(response.error_code, 0);
        assert_eq!(response.description, "Telegram couldn't serve the file (HTTP 403).");
        assert!(!error.is_unreachable());
        assert!(!error.to_string().contains(TOKEN), "{error}");
        assert!(!format!("{error:?}").contains(TOKEN), "{error:?}");
        assert!(!laravel::Error::from(error).to_string().contains(TOKEN));
    }

    #[tokio::test]
    async fn downloads_return_the_body() {
        let url = serve_once("HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;

        let bytes = transport_at(url).download("default", "photos/a.jpg").await.unwrap();

        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn tokens_are_masked() {
        assert_eq!(
            mask_token(&format!("https://example.com/bot{TOKEN}/hook?x=1")),
            "https://example.com/bot<token>/hook?x=1"
        );
        assert_eq!(mask_token(&format!("{TOKEN} and {TOKEN}")), "<token> and <token>");
        assert_eq!(
            mask_token("https://example.com/api/telegram/default/webhook"),
            "https://example.com/api/telegram/default/webhook"
        );
        assert_eq!(mask_token("12:short"), "12:short");
    }
}
