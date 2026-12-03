//! Telegram Stars payments: typed invoice payloads and invoices to send.

pub(crate) mod invoice;
mod payload;

pub use invoice::InvoiceBuilder;
pub use payload::{Payload, decode_payload, encode_payload};
