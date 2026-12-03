use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::callback_data::{PAYLOAD, decode_with, encode_with};

/// A value carried by an invoice and handed back, parsed, with its pre-checkout query and payment.
///
/// It is written like [`CallbackData`](crate::CallbackData), in the same compact text format, but
/// may take up to Telegram's 128 bytes of invoice payload. Payload prefixes are their own
/// namespace: a payload and a callback type can share a prefix.
///
/// ```
/// use serde::{Deserialize, Serialize};
/// use telegram_laravel::payments::{Payload, encode_payload};
///
/// #[derive(Serialize, Deserialize)]
/// enum Order {
///     Pro,
///     Credits(u32),
/// }
///
/// impl Payload for Order {
///     const PREFIX: &'static str = "order";
/// }
///
/// assert_eq!(encode_payload(&Order::Credits(5))?, "order:Credits:5");
/// # Ok::<(), laravel::Error>(())
/// ```
pub trait Payload: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Starts every payload of this type and tells it apart from other payloads on the bot.
    /// Keep it short, non-empty and free of `:`.
    const PREFIX: &'static str;
}

/// Writes `value` as an invoice payload: its prefix, then its fields separated by `:`.
///
/// # Errors
///
/// Fails when the value doesn't fit in 128 bytes or doesn't read back as itself.
pub fn encode_payload<T: Payload>(value: &T) -> laravel::Result<String> {
    encode_with(&PAYLOAD, T::PREFIX, value)
}

/// Reads an invoice payload written by [`encode_payload`] back into a `T`.
///
/// # Errors
///
/// Fails when `data` doesn't start with the type's prefix or doesn't decode as the type.
pub fn decode_payload<T: Payload>(data: &str) -> laravel::Result<T> {
    decode_with(&PAYLOAD, T::PREFIX, data)
}
