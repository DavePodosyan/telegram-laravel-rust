use serde::Serialize;
use serde::ser::{self, Impossible, Serializer};

use super::Error;

const SUPPORTED: &str = "Callback data fields can be numbers, `bool`, `char`, strings, enums without data, or `Option` of those; put an id in the button and look the details up when it's pressed.";

/// Why a struct's fields might not line up with their positions in the data.
pub(super) const POSITIONAL: &str = "Callback data matches fields by position, so #[serde(alias)], #[serde(skip_serializing)], #[serde(skip_serializing_if)] and #[serde(flatten)] can't be used on its fields; remove them.";

/// Writes a top-level value as its escaped fields, without the prefix.
pub(super) fn to_fields<T: Serialize + ?Sized>(value: &T) -> Result<Vec<String>, Error> {
    let mut fields = Vec::new();
    value.serialize(Top { fields: &mut fields })?;

    Ok(fields)
}

/// Writes `\` as `\\`, `:` as `\:`, and an empty string as `\0`.
pub(super) fn escape(value: &str) -> String {
    if value.is_empty() {
        return "\\0".to_owned();
    }

    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '\\' | ':') {
            escaped.push('\\');
        }
        escaped.push(c);
    }

    escaped
}

fn not_a_container(what: &str) -> Error {
    Error(format!(
        "callback data must be a struct, unit struct or enum, not {what}. Wrap the value in a struct."
    ))
}

struct Top<'a> {
    fields: &'a mut Vec<String>,
}

impl<'a> Top<'a> {
    fn compound(self, variant: Option<&'static str>) -> Compound<'a> {
        if let Some(variant) = variant {
            self.fields.push(escape(variant));
        }

        Compound {
            fields: self.fields,
            variant,
            index: 0,
        }
    }
}

macro_rules! reject {
    ($($method:ident($($ty:ty),*) => $what:expr;)*) => {
        $(
            fn $method(self, $(_: $ty),*) -> Result<(), Error> {
                Err(not_a_container($what))
            }
        )*
    };
}

impl<'a> Serializer for Top<'a> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Impossible<(), Error>;
    type SerializeTuple = Impossible<(), Error>;
    type SerializeTupleStruct = Compound<'a>;
    type SerializeTupleVariant = Compound<'a>;
    type SerializeMap = Impossible<(), Error>;
    type SerializeStruct = Compound<'a>;
    type SerializeStructVariant = Compound<'a>;

    reject! {
        serialize_bool(bool) => "a `bool`";
        serialize_i8(i8) => "a number";
        serialize_i16(i16) => "a number";
        serialize_i32(i32) => "a number";
        serialize_i64(i64) => "a number";
        serialize_i128(i128) => "a number";
        serialize_u8(u8) => "a number";
        serialize_u16(u16) => "a number";
        serialize_u32(u32) => "a number";
        serialize_u64(u64) => "a number";
        serialize_u128(u128) => "a number";
        serialize_f32(f32) => "a number";
        serialize_f64(f64) => "a number";
        serialize_char(char) => "a `char`";
        serialize_str(&str) => "a string";
        serialize_bytes(&[u8]) => "bytes";
        serialize_none() => "an `Option`";
    }

    fn serialize_some<T: Serialize + ?Sized>(self, _: &T) -> Result<(), Error> {
        Err(not_a_container("an `Option`"))
    }

    fn serialize_unit(self) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Result<(), Error> {
        self.fields.push(escape(variant));

        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<(), Error> {
        value.serialize(Field::new(self.fields, "field `0`".to_owned()))
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        let mut compound = self.compound(Some(variant));
        ser::SerializeTupleVariant::serialize_field(&mut compound, value)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Error> {
        Err(not_a_container("a sequence"))
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Error> {
        Err(not_a_container("a tuple"))
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound(None))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Compound<'a>, Error> {
        Ok(self.compound(Some(variant)))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Error> {
        Err(Error(format!(
            "callback data must be a struct, unit struct or enum, not a map. {POSITIONAL}"
        )))
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound(None))
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Compound<'a>, Error> {
        Ok(self.compound(Some(variant)))
    }
}

/// The fields of a top-level struct or enum variant.
struct Compound<'a> {
    fields: &'a mut Vec<String>,
    variant: Option<&'static str>,
    index: usize,
}

impl Compound<'_> {
    fn push<T: Serialize + ?Sized>(&mut self, name: Option<&'static str>, value: &T) -> Result<(), Error> {
        let mut label = match name {
            Some(name) => format!("field `{name}`"),
            None => format!("field `{}`", self.index),
        };
        if let Some(variant) = self.variant {
            label.push_str(&format!(" of variant `{variant}`"));
        }
        self.index += 1;

        value.serialize(Field::new(self.fields, label))
    }
}

impl ser::SerializeStruct for Compound<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        self.push(Some(key), value)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeStructVariant for Compound<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        self.push(Some(key), value)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeTupleStruct for Compound<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push(None, value)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeTupleVariant for Compound<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push(None, value)
    }

    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

/// Writes one field's value.
struct Field<'a> {
    fields: &'a mut Vec<String>,
    label: String,
    in_option: bool,
}

impl<'a> Field<'a> {
    fn new(fields: &'a mut Vec<String>, label: String) -> Self {
        Self {
            fields,
            label,
            in_option: false,
        }
    }

    fn write(self, value: String) -> Result<(), Error> {
        self.fields.push(value);

        Ok(())
    }

    fn unsupported(&self, what: &str) -> Error {
        Error(format!("{} is {what}. {SUPPORTED}", self.label))
    }
}

macro_rules! display {
    ($($method:ident($ty:ty);)*) => {
        $(
            fn $method(self, value: $ty) -> Result<(), Error> {
                self.write(value.to_string())
            }
        )*
    };
}

impl Serializer for Field<'_> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Impossible<(), Error>;
    type SerializeTuple = Impossible<(), Error>;
    type SerializeTupleStruct = Impossible<(), Error>;
    type SerializeTupleVariant = Impossible<(), Error>;
    type SerializeMap = Impossible<(), Error>;
    type SerializeStruct = Impossible<(), Error>;
    type SerializeStructVariant = Impossible<(), Error>;

    display! {
        serialize_i8(i8);
        serialize_i16(i16);
        serialize_i32(i32);
        serialize_i64(i64);
        serialize_i128(i128);
        serialize_u8(u8);
        serialize_u16(u16);
        serialize_u32(u32);
        serialize_u64(u64);
        serialize_u128(u128);
        serialize_f32(f32);
        serialize_f64(f64);
    }

    fn serialize_bool(self, value: bool) -> Result<(), Error> {
        self.write(if value { "1" } else { "0" }.to_owned())
    }

    fn serialize_char(self, value: char) -> Result<(), Error> {
        self.write(escape(value.encode_utf8(&mut [0; 4])))
    }

    fn serialize_str(self, value: &str) -> Result<(), Error> {
        self.write(escape(value))
    }

    fn serialize_bytes(self, _: &[u8]) -> Result<(), Error> {
        Err(self.unsupported("bytes"))
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.write(String::new())
    }

    fn serialize_some<T: Serialize + ?Sized>(mut self, value: &T) -> Result<(), Error> {
        if self.in_option {
            return Err(self.unsupported("an `Option` inside an `Option`"));
        }
        self.in_option = true;

        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        Err(self.unsupported("`()`"))
    }

    fn serialize_unit_struct(self, name: &'static str) -> Result<(), Error> {
        Err(self.unsupported(&format!("the unit struct `{name}`")))
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Result<(), Error> {
        self.write(escape(variant))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: &T,
    ) -> Result<(), Error> {
        Err(self.unsupported(&format!("the enum variant `{name}::{variant}`, which carries data")))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Error> {
        Err(self.unsupported("a sequence"))
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Error> {
        Err(self.unsupported("a tuple"))
    }

    fn serialize_tuple_struct(self, name: &'static str, _: usize) -> Result<Self::SerializeTupleStruct, Error> {
        Err(self.unsupported(&format!("the struct `{name}`")))
    }

    fn serialize_tuple_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, Error> {
        Err(self.unsupported(&format!("the enum variant `{name}::{variant}`, which carries data")))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Error> {
        Err(self.unsupported("a map"))
    }

    fn serialize_struct(self, name: &'static str, _: usize) -> Result<Self::SerializeStruct, Error> {
        Err(self.unsupported(&format!("the struct `{name}`")))
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, Error> {
        Err(self.unsupported(&format!("the enum variant `{name}::{variant}`, which carries data")))
    }
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escapes_separators_backslashes_and_empty_strings() {
        assert_eq!(escape("plain"), "plain");
        assert_eq!(escape("a:b"), "a\\:b");
        assert_eq!(escape("a\\b"), "a\\\\b");
        assert_eq!(escape(""), "\\0");
        assert_eq!(escape("\\0"), "\\\\0");
    }
}
