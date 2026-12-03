use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use frankenstein::AsyncTelegramApi;
use frankenstein::client_reqwest::Bot as ReqwestBot;
use frankenstein::response::{ErrorResponse, MethodResponse};
use frankenstein::types::BotFullInfo;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::config::env_prefix;
use crate::testing::fake::FakeState;

/// One Bot API request on its way to Telegram.
pub(crate) struct Call {
    pub method: String,
    pub params: Value,
    pub files: Vec<(String, PathBuf)>,
    /// Calls the package makes for itself, which the fake doesn't record.
    pub internal: bool,
}

/// Carries a [`Call`] to Telegram, or to the fake, and returns the full response object.
#[async_trait]
pub(crate) trait Transport: Send + Sync {
    async fn call(&self, bot: &str, call: Call) -> Result<Value, frankenstein::Error>;
}

pub(crate) struct HttpTransport {
    bot: ReqwestBot,
}

impl HttpTransport {
    pub(crate) fn new(token: &str) -> Self {
        Self {
            bot: ReqwestBot::new(token),
        }
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn call(&self, _bot: &str, call: Call) -> Result<Value, frankenstein::Error> {
        if call.files.is_empty() {
            return self.bot.request(&call.method, Some(call.params)).await;
        }

        let files = call
            .files
            .iter()
            .map(|(name, path)| (name.as_str(), path.clone()))
            .collect();

        self.bot.request_with_form_data(&call.method, call.params, files).await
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
}

/// The text to show for a failed request: Telegram's description for API errors, not their `Debug`
/// form. Request URLs are left out, since they carry the bot's token.
pub(crate) fn describe(error: &frankenstein::Error) -> String {
    match error {
        frankenstein::Error::Api(response) => response.description.clone(),
        frankenstein::Error::HttpReqwest(http) => match http.url() {
            Some(url) => error.to_string().replace(url.as_str(), "the Bot API"),
            None => error.to_string(),
        },
        error => error.to_string(),
    }
}

pub(crate) fn api_error(description: &str) -> frankenstein::Error {
    frankenstein::Error::Api(ErrorResponse {
        ok: false,
        description: description.to_owned(),
        error_code: 500,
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
}

impl Client {
    pub(crate) fn new(
        bot: &str,
        transport: Arc<dyn Transport>,
        configured_username: Option<String>,
        fake: Option<Arc<FakeState>>,
    ) -> Self {
        Self {
            bot: bot.to_owned(),
            transport,
            username: Arc::default(),
            configured_username,
            fake,
            unregistered: None,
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

    async fn fetch_username(&self) -> laravel::Result<String> {
        let call = Call {
            method: "getMe".to_owned(),
            params: Value::Object(Default::default()),
            files: Vec::new(),
            internal: true,
        };

        let response = self
            .transport
            .call(&self.bot, call)
            .await
            .map_err(|error| laravel::abort_with(500, describe(&error)))?;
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

    async fn send<Output: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
        files: Vec<(String, PathBuf)>,
    ) -> Result<Output, frankenstein::Error> {
        let call = Call {
            method: method.to_owned(),
            params,
            files,
            internal: false,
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

        self.send(method, params, Vec::new()).await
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

        self.send(method, encode(&params)?, files).await
    }
}
