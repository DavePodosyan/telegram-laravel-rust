use serde::{Deserialize, Serialize};

use telegram_laravel::CallbackData;
use telegram_laravel::callback_data::{decode, encode};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Vote {
    poll: u32,
    choice: Choice,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Choice {
    Yes,
    #[serde(rename = "y")]
    Renamed,
}

impl CallbackData for Vote {
    const PREFIX: &'static str = "vote";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Refresh;

impl CallbackData for Refresh {
    const PREFIX: &'static str = "refresh";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Lang {
    En,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum SettingsAction {
    Pick(Lang),
    Back,
    Move { x: i8, y: i8 },
    Resize(u16, u16),
}

impl CallbackData for SettingsAction {
    const PREFIX: &'static str = "settings";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Mixed {
    on: bool,
    off: bool,
    missing: Option<u8>,
    last: u8,
}

impl CallbackData for Mixed {
    const PREFIX: &'static str = "p";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Text {
    value: String,
    maybe: Option<String>,
    letter: char,
}

impl CallbackData for Text {
    const PREFIX: &'static str = "t";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct V1 {
    a: u8,
}

impl CallbackData for V1 {
    const PREFIX: &'static str = "p";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct V2 {
    a: u8,
    #[serde(default)]
    b: u8,
}

impl CallbackData for V2 {
    const PREFIX: &'static str = "p";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Pair {
    a: u8,
    b: String,
}

impl CallbackData for Pair {
    const PREFIX: &'static str = "p";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Inner {
    id: u8,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Nested {
    inner: Inner,
}

impl CallbackData for Nested {
    const PREFIX: &'static str = "n";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Listed {
    items: Vec<u8>,
}

impl CallbackData for Listed {
    const PREFIX: &'static str = "l";
}

fn round_trip<T: CallbackData + std::fmt::Debug + PartialEq>(value: T, expected: &str) {
    let encoded = encode(&value).unwrap();

    assert_eq!(encoded, expected);
    assert_eq!(decode::<T>(&encoded).unwrap(), value);
}

fn message(error: laravel::Error) -> String {
    error.to_string()
}

#[test]
fn structs_encode_fields_in_order() {
    round_trip(
        Vote {
            poll: 7,
            choice: Choice::Yes,
        },
        "vote:7:Yes",
    );
}

#[test]
fn unit_structs_are_just_the_prefix() {
    round_trip(Refresh, "refresh");
}

#[test]
fn enums_write_the_variant_then_fields() {
    round_trip(SettingsAction::Pick(Lang::En), "settings:Pick:En");
    round_trip(SettingsAction::Back, "settings:Back");
    round_trip(SettingsAction::Move { x: 1, y: -2 }, "settings:Move:1:-2");
    round_trip(SettingsAction::Resize(3, 4), "settings:Resize:3:4");
}

#[test]
fn bools_options_and_renames() {
    round_trip(
        Mixed {
            on: true,
            off: false,
            missing: None,
            last: 3,
        },
        "p:1:0::3",
    );
    round_trip(
        Mixed {
            on: true,
            off: true,
            missing: Some(2),
            last: 3,
        },
        "p:1:1:2:3",
    );
    round_trip(
        Vote {
            poll: 1,
            choice: Choice::Renamed,
        },
        "vote:1:y",
    );
}

#[test]
fn strings_escape_separators() {
    round_trip(
        Text {
            value: "a:b\\c".into(),
            maybe: Some("x:".into()),
            letter: ':',
        },
        "t:a\\:b\\\\c:x\\::\\:",
    );

    let empty = encode(&Text {
        value: String::new(),
        maybe: Some(String::new()),
        letter: 'z',
    })
    .unwrap();
    let none = encode(&Text {
        value: String::new(),
        maybe: None,
        letter: 'z',
    })
    .unwrap();

    assert_eq!(empty, "t:\\0:\\0:z");
    assert_eq!(none, "t:\\0::z");
    assert_eq!(decode::<Text>(&empty).unwrap().maybe, Some(String::new()));
    assert_eq!(decode::<Text>(&none).unwrap().maybe, None);
    assert_eq!(decode::<Text>("t:\\\\0::z").unwrap().value, "\\0");
}

#[test]
fn the_limit_counts_bytes() {
    let fits = Text {
        value: format!("{}a", "é".repeat(29)),
        maybe: None,
        letter: 'z',
    };

    assert_eq!(encode(&fits).unwrap().len(), 64);

    let over = Text {
        value: "é".repeat(30),
        maybe: None,
        letter: 'z',
    };
    let error = message(encode(&over).unwrap_err());

    assert!(error.contains("65"), "{error}");
    assert!(error.contains("64"), "{error}");
    assert!(error.contains("Text"), "{error}");
}

#[test]
fn trailing_default_fields_decode_from_old_data() {
    let old = encode(&V1 { a: 1 }).unwrap();

    assert_eq!(decode::<V2>(&old).unwrap(), V2 { a: 1, b: 0 });
    assert_eq!(decode::<V2>("p:1:2").unwrap(), V2 { a: 1, b: 2 });

    let error = message(decode::<Pair>("p:x:1").unwrap_err());

    assert!(error.contains("Pair"), "{error}");
    assert!(error.contains("`a`"), "{error}");
    assert!(decode::<Pair>("p:1").is_err());
}

#[test]
fn unsupported_types_explain() {
    let nested = message(encode(&Nested { inner: Inner { id: 1 } }).unwrap_err());

    assert!(nested.contains("Nested"), "{nested}");
    assert!(nested.contains("`inner`"), "{nested}");

    let listed = message(encode(&Listed { items: vec![1] }).unwrap_err());

    assert!(listed.contains("Listed"), "{listed}");
    assert!(listed.contains("`items`"), "{listed}");
}

#[test]
fn wrong_prefix_or_extra_fields_fail_to_decode() {
    let wrong = message(decode::<Vote>("votes:7:Yes").unwrap_err());

    assert!(wrong.contains("vote"), "{wrong}");
    assert!(wrong.contains("Vote"), "{wrong}");
    assert!(decode::<Vote>("vote:7:Yes:extra").is_err());
    assert!(decode::<Refresh>("refresh:1").is_err());
    assert!(decode::<SettingsAction>("settings").is_err());
    assert!(decode::<SettingsAction>("settings:Back:1").is_err());
    assert!(decode::<SettingsAction>("settings:Nope").is_err());
    assert!(decode::<Text>("t:a\\x::z").is_err());
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Aliased {
    #[serde(alias = "z")]
    a: u8,
    b: u8,
}

impl CallbackData for Aliased {
    const PREFIX: &'static str = "p";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Skipping {
    a: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    b: Option<u8>,
    c: u8,
}

impl CallbackData for Skipping {
    const PREFIX: &'static str = "p";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Flattened {
    a: u8,
    #[serde(flatten)]
    inner: Inner,
}

impl CallbackData for Flattened {
    const PREFIX: &'static str = "p";
}

#[test]
fn field_attributes_that_break_positions_fail_to_encode() {
    let aliased = message(encode(&Aliased { a: 1, b: 2 }).unwrap_err());

    assert!(aliased.contains("Aliased"), "{aliased}");
    assert!(aliased.contains("#[serde(alias)]"), "{aliased}");

    let skipping = message(encode(&Skipping { a: 1, b: None, c: 3 }).unwrap_err());

    assert!(skipping.contains("Skipping"), "{skipping}");
    assert!(skipping.contains("#[serde(skip_serializing_if)]"), "{skipping}");

    let flattened = message(
        encode(&Flattened {
            a: 1,
            inner: Inner { id: 2 },
        })
        .unwrap_err(),
    );

    assert!(flattened.contains("Flattened"), "{flattened}");
    assert!(flattened.contains("#[serde(flatten)]"), "{flattened}");
}

#[test]
fn hostile_data_fails_to_decode_without_panicking() {
    assert!(decode::<Vote>("vote:").is_err());
    assert!(decode::<Vote>("vote::").is_err());
    assert!(decode::<Vote>("vote:7:Yes\\").is_err());
    assert!(decode::<Text>("t:a::z\\").is_err());
    assert!(decode::<Text>("t:\\").is_err());
    assert!(decode::<Text>("t:a\\n::z").is_err());
    assert!(decode::<Text>("t:\\日::z").is_err());
    assert!(decode::<Text>("t:日本\\").is_err());
    assert!(decode::<Text>("t:a::日\\:").is_err());
}

#[test]
fn multibyte_text_beside_escapes_round_trips() {
    round_trip(
        Text {
            value: "日:本".into(),
            maybe: Some("é\\ü:".into()),
            letter: '€',
        },
        "t:日\\:本:é\\\\ü\\::€",
    );

    assert_eq!(decode::<Text>("t:\\:日::\\:").unwrap().value, ":日");
}

#[test]
fn error_messages_name_callback_data() {
    assert_eq!(
        message(encode(&Listed { items: vec![1] }).unwrap_err()),
        "Can't encode `callback_data::Listed` as callback data: field `items` is a sequence. Callback data fields can be numbers, `bool`, `char`, strings, enums without data, or `Option` of those; put an id in the button and look the details up when it's pressed."
    );
    assert_eq!(
        message(decode::<Text>("t:a\\x::z").unwrap_err()),
        "The callback data `t:a\\x::z` doesn't decode as `callback_data::Text`: field `value`: `\\x` isn't an escape callback data uses (only `\\:`, `\\\\`, and `\\0` as a whole field). Buttons made before the type changed stop decoding when a variant is renamed, or a field is removed, reordered or retyped; add new fields at the end with #[serde(default)]."
    );
}
