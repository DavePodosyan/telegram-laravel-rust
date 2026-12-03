use std::str::FromStr;

use serde::de::value::StringDeserializer;
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, VariantAccess,
    Visitor,
};
use serde::forward_to_deserialize_any;

use super::Error;

/// Reads a value from the data after its prefix: empty, or `:` followed by the fields.
pub(super) fn from_fields<T: DeserializeOwned>(rest: &str) -> Result<T, Error> {
    let fields = match rest.strip_prefix(':') {
        Some(fields) => split(fields),
        None => Vec::new(),
    };

    T::deserialize(Top { fields: &fields })
}

/// Splits on every `:` that isn't escaped, keeping the escapes for [`unescape`].
fn split(data: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut chars = data.char_indices();

    while let Some((index, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            ':' => {
                fields.push(&data[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    fields.push(&data[start..]);

    fields
}

/// Reverses [`super::ser::escape`].
fn unescape(field: &str) -> Result<String, Error> {
    if field == "\\0" {
        return Ok(String::new());
    }

    let mut value = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            value.push(c);
            continue;
        }
        match chars.next() {
            Some(escaped @ ('\\' | ':')) => value.push(escaped),
            Some(other) => {
                return Err(Error(format!(
                    "`\\{other}` isn't an escape callback data uses (only `\\:`, `\\\\`, and `\\0` as a whole field)"
                )));
            }
            None => return Err(Error("the field ends in an unescaped `\\`".to_owned())),
        }
    }

    Ok(value)
}

fn in_field(label: &str, error: Error) -> Error {
    Error(format!("{label}: {error}"))
}

fn extra(fields: &[&str], expected: usize) -> Error {
    Error(format!(
        "expected {expected} fields after the prefix, found {}",
        fields.len()
    ))
}

struct Top<'a> {
    fields: &'a [&'a str],
}

impl<'de> Deserializer<'de> for Top<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error(
            "callback data types must be a struct, unit struct or enum".to_owned(),
        ))
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if !self.fields.is_empty() {
            return Err(extra(self.fields, 0));
        }

        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        match self.fields {
            [field] => visitor
                .visit_newtype_struct(Field(field))
                .map_err(|error| in_field("field `0`", error)),
            _ => Err(extra(self.fields, 1)),
        }
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        Fields::new(self.fields, None).visit_seq(len, visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        names: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        Fields::new(self.fields, None).visit_map(names, visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.fields.split_first() {
            Some((variant, fields)) => visitor.visit_enum(Variant { variant, fields }),
            None => Err(Error(format!(
                "the variant name is missing; expected one of {}",
                variants.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(", "),
            ))),
        }
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option seq tuple map identifier ignored_any
    }
}

/// The fields of a top-level struct or enum variant, read one at a time.
struct Fields<'a> {
    fields: &'a [&'a str],
    variant: Option<&'a str>,
    names: &'static [&'static str],
    index: usize,
}

impl<'a> Fields<'a> {
    fn new(fields: &'a [&'a str], variant: Option<&'a str>) -> Self {
        Self {
            fields,
            variant,
            names: &[],
            index: 0,
        }
    }

    fn label(&self, index: usize) -> String {
        let mut label = match self.names.get(index) {
            Some(name) => format!("field `{name}`"),
            None => format!("field `{index}`"),
        };
        if let Some(variant) = self.variant {
            label.push_str(&format!(" of variant `{variant}`"));
        }

        label
    }

    fn visit_seq<'de, V: Visitor<'de>>(mut self, len: usize, visitor: V) -> Result<V::Value, Error> {
        if self.fields.len() > len {
            return Err(extra(self.fields, len));
        }

        visitor.visit_seq(&mut self)
    }

    fn visit_map<'de, V: Visitor<'de>>(
        mut self,
        names: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if self.fields.len() > names.len() {
            return Err(extra(self.fields, names.len()));
        }
        self.names = names;

        visitor.visit_map(&mut self)
    }

    fn next_field<'de, S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, Error> {
        let index = self.index;
        self.index += 1;

        seed.deserialize(Field(self.fields[index]))
            .map_err(|error| in_field(&self.label(index), error))
    }
}

impl<'de> SeqAccess<'de> for Fields<'_> {
    type Error = Error;

    fn next_element_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, Error> {
        if self.index == self.fields.len() {
            return Ok(None);
        }

        self.next_field(seed).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.fields.len() - self.index)
    }
}

impl<'de> MapAccess<'de> for Fields<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        if self.index == self.fields.len() {
            return Ok(None);
        }

        let name: StringDeserializer<Error> = self.names[self.index].to_owned().into_deserializer();
        seed.deserialize(name).map(Some)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, Error> {
        self.next_field(seed)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.fields.len() - self.index)
    }
}

/// A top-level enum's variant name and the fields after it.
struct Variant<'a> {
    variant: &'a str,
    fields: &'a [&'a str],
}

impl<'de, 'a> EnumAccess<'de> for Variant<'a> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<(S::Value, Self), Error> {
        let name: StringDeserializer<Error> = unescape(self.variant)?.into_deserializer();

        Ok((seed.deserialize(name)?, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        if self.fields.is_empty() {
            Ok(())
        } else {
            Err(extra(self.fields, 0))
        }
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, Error> {
        let mut fields = Fields::new(self.fields, Some(self.variant));
        if self.fields.len() != 1 {
            return Err(extra(self.fields, 1));
        }

        fields.next_field(seed)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        Fields::new(self.fields, Some(self.variant)).visit_seq(len, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(self, names: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        Fields::new(self.fields, Some(self.variant)).visit_map(names, visitor)
    }
}

/// One field's escaped text.
struct Field<'a>(&'a str);

impl Field<'_> {
    fn parse<T: FromStr>(&self, what: &str) -> Result<T, Error> {
        let value = unescape(self.0)?;

        value
            .parse()
            .map_err(|_| Error(format!("expected {what}, found `{value}`")))
    }
}

macro_rules! parse {
    ($($method:ident => $visit:ident, $what:expr;)*) => {
        $(
            fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
                visitor.$visit(self.parse($what)?)
            }
        )*
    };
}

impl<'de> Deserializer<'de> for Field<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error(
            "this field's type can't be read from callback data; use numbers, `bool`, `char`, strings, enums without data, or `Option` of those".to_owned(),
        ))
    }

    parse! {
        deserialize_i8 => visit_i8, "an integer";
        deserialize_i16 => visit_i16, "an integer";
        deserialize_i32 => visit_i32, "an integer";
        deserialize_i64 => visit_i64, "an integer";
        deserialize_i128 => visit_i128, "an integer";
        deserialize_u8 => visit_u8, "a non-negative integer";
        deserialize_u16 => visit_u16, "a non-negative integer";
        deserialize_u32 => visit_u32, "a non-negative integer";
        deserialize_u64 => visit_u64, "a non-negative integer";
        deserialize_u128 => visit_u128, "a non-negative integer";
        deserialize_f32 => visit_f32, "a number";
        deserialize_f64 => visit_f64, "a number";
        deserialize_char => visit_char, "a single character";
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            "1" => visitor.visit_bool(true),
            "0" => visitor.visit_bool(false),
            other => Err(Error(format!("expected `1` or `0`, found `{other}`"))),
        }
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_string(unescape(self.0)?)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.0.is_empty() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_enum(UnitVariant(unescape(self.0)?))
    }

    forward_to_deserialize_any! {
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

/// An enum field, which can only be a variant without data.
struct UnitVariant(String);

impl<'de> EnumAccess<'de> for UnitVariant {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<(S::Value, Self), Error> {
        let name: StringDeserializer<Error> = self.0.clone().into_deserializer();

        Ok((seed.deserialize(name)?, self))
    }
}

impl<'de> VariantAccess<'de> for UnitVariant {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, _: S) -> Result<S::Value, Error> {
        Err(data_variant(&self.0))
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, _: V) -> Result<V::Value, Error> {
        Err(data_variant(&self.0))
    }

    fn struct_variant<V: Visitor<'de>>(self, _: &'static [&'static str], _: V) -> Result<V::Value, Error> {
        Err(data_variant(&self.0))
    }
}

fn data_variant(variant: &str) -> Error {
    Error(format!(
        "the variant `{variant}` carries data, which callback data fields can't hold"
    ))
}

#[cfg(test)]
mod tests {
    use super::{split, unescape};

    #[test]
    fn splits_only_on_unescaped_separators() {
        assert_eq!(split("a:b"), ["a", "b"]);
        assert_eq!(split("a\\:b:c"), ["a\\:b", "c"]);
        assert_eq!(split("a\\\\:b"), ["a\\\\", "b"]);
        assert_eq!(split("1::3"), ["1", "", "3"]);
        assert_eq!(split(""), [""]);
    }

    #[test]
    fn unescapes_what_escape_writes() {
        assert_eq!(unescape("a\\:b\\\\c").unwrap(), "a:b\\c");
        assert_eq!(unescape("\\0").unwrap(), "");
        assert!(unescape("a\\0").is_err());
        assert!(unescape("a\\").is_err());
    }
}
