use std::borrow::Cow;
use std::fmt;
use std::net::IpAddr;
use std::str;
use std::str::FromStr;
use std::{any::type_name, marker::PhantomData};

#[cfg(feature = "chrono")]
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
#[cfg(feature = "jiff")]
use jiff::{Timestamp, ZonedDateTime, civil, fmt::temporal::Pieces, tz::TimeZone};

use crate::ser::Context;
use crate::{
    Accumulate, Deserializer, Error, FromXml, Id, Kind, Serializer, ToXml, valid_xml_character,
};

// Deserializer

/// Deserialize a value from a string using FromStr
///
/// Helper function for deserializing types that implement `FromStr`.
pub fn from_xml_str<T: FromStr>(
    into: &mut Option<T>,
    field: &'static str,
    deserializer: &mut Deserializer<'_, '_>,
) -> Result<(), Error> {
    if into.is_some() {
        return Err(Error::DuplicateValue(field));
    }

    let Some(value) = deserializer.take_str()? else {
        return Ok(());
    };

    match T::from_str(value.as_ref()) {
        Ok(value) => {
            *into = Some(value);
            Ok(())
        }
        Err(_) => Err(Error::UnexpectedValue(format!(
            "unable to parse {} from `{value}`",
            type_name::<T>()
        ))),
    }
}

struct FromXmlStr<T: FromStr>(T);

impl<'xml, T: FromStr> FromXml<'xml> for FromXmlStr<T> {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'_, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match T::from_str(value.as_ref()) {
            Ok(value) => {
                *into = Some(Self(value));
                Ok(())
            }
            Err(_) => Err(Error::UnexpectedValue(format!(
                "unable to parse {} from `{value}` for {field}",
                type_name::<T>()
            ))),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

impl<'xml> FromXml<'xml> for bool {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        let value = match value.as_ref() {
            "true" | "1" => true,
            "false" | "0" => false,
            val => {
                return Err(Error::UnexpectedValue(format!(
                    "unable to parse bool from '{val}' for {field}"
                )));
            }
        };

        *into = Some(value);
        Ok(())
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

// Serializer

/// Serialize a value to XML using Display
///
/// Helper function for serializing types that implement `Display`.
pub fn display_to_xml(
    value: &impl fmt::Display,
    field: Option<Id<'_>>,
    serializer: &mut Serializer<'_, impl fmt::Write + ?Sized>,
) -> Result<(), Error> {
    DisplayToXml(value).serialize(field, serializer)
}

struct DisplayToXml<'a, T: fmt::Display>(pub &'a T);

impl<T> ToXml for DisplayToXml<'_, T>
where
    T: fmt::Display,
{
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        let element = match field {
            Some(id) => {
                let element = serializer.write_start(id.name, id.ns, None::<Context<0>>)?;
                serializer.end_start()?;
                Some(element)
            }
            None => None,
        };

        serializer.write_str(self.0)?;
        if let Some(element) = element {
            serializer.write_close(element)?;
        }

        Ok(())
    }
}

macro_rules! to_xml_for_number {
    ($typ:ty) => {
        impl ToXml for $typ {
            fn serialize<W: fmt::Write + ?Sized>(
                &self,
                field: Option<Id<'_>>,
                serializer: &mut Serializer<'_, W>,
            ) -> Result<(), Error> {
                DisplayToXml(self).serialize(field, serializer)
            }
        }
    };
}

macro_rules! from_xml_for_number {
    ($typ:ty) => {
        impl<'xml> FromXml<'xml> for $typ {
            #[inline]
            fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
                match field {
                    Some(field) => id == field,
                    None => false,
                }
            }

            fn deserialize<'cx>(
                into: &mut Self::Accumulator,
                field: &'static str,
                deserializer: &mut Deserializer<'cx, 'xml>,
            ) -> Result<(), Error> {
                if into.is_some() {
                    return Err(Error::DuplicateValue(field));
                }

                let Some(value) = deserializer.take_str()? else {
                    return Ok(());
                };

                match <$typ>::from_str(value.as_ref().trim()) {
                    Ok(value) => *into = Some(value),
                    Err(_) => {
                        return Err(Error::UnexpectedValue(format!(
                            "unable to parse number {} from `{value}` for {field}",
                            type_name::<$typ>()
                        )));
                    }
                }

                Ok(())
            }

            type Accumulator = Option<Self>;
            const KIND: Kind = Kind::Scalar;
        }
    };
}

from_xml_for_number!(i8);
from_xml_for_number!(i16);
from_xml_for_number!(i32);
from_xml_for_number!(i64);
from_xml_for_number!(isize);
from_xml_for_number!(u8);
from_xml_for_number!(u16);
from_xml_for_number!(u32);
from_xml_for_number!(u64);
from_xml_for_number!(usize);
from_xml_for_number!(f32);
from_xml_for_number!(f64);

impl<'xml> FromXml<'xml> for char {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let mut value = None;
        FromXmlStr::<Self>::deserialize(&mut value, field, deserializer)?;
        if let Some(value) = value {
            *into = Some(value.0);
        }

        Ok(())
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

impl<'xml> FromXml<'xml> for String {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        *into = Some(match deserializer.take_str()? {
            Some(value) => value.into_owned(),
            None => Self::new(),
        });

        Ok(())
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

impl<'xml, 'a> FromXml<'xml> for Cow<'a, str> {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'_, 'xml>,
    ) -> Result<(), Error> {
        if into.inner.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        into.inner = Some(match deserializer.take_str()? {
            Some(value) => value.into_owned().into(),
            None => "".into(),
        });

        Ok(())
    }

    type Accumulator = CowStrAccumulator<'xml, 'a>;
    const KIND: Kind = Kind::Scalar;
}

/// Accumulator for deserializing `Cow<str>` values
#[allow(unnameable_types)]
#[derive(Default)]
pub struct CowStrAccumulator<'xml, 'a> {
    pub(crate) inner: Option<Cow<'a, str>>,
    marker: PhantomData<&'xml str>,
}

impl<'a> Accumulate<Cow<'a, str>> for CowStrAccumulator<'_, 'a> {
    fn try_done(self, field: &'static str) -> Result<Cow<'a, str>, Error> {
        match self.inner {
            Some(inner) => Ok(inner),
            None => Err(Error::MissingValue(field)),
        }
    }
}

// The `FromXml` implementation for `Cow<'a, [T]>` always builds a `Cow::Owned`:
// it is not possible to deserialize into a `Cow::Borrowed` because there's no
// place to store the originating slice (length only known at run-time).
impl<'xml, T: FromXml<'xml>> FromXml<'xml> for Cow<'_, [T]>
where
    [T]: ToOwned<Owned = Vec<T>>,
{
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        T::matches(id, field)
    }

    fn deserialize(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'_, 'xml>,
    ) -> Result<(), Error> {
        let mut value = T::Accumulator::default();
        T::deserialize(&mut value, field, deserializer)?;
        into.push(value.try_done(field)?);
        Ok(())
    }

    type Accumulator = Vec<T>;
    const KIND: Kind = Kind::Scalar;
}

impl<T: ToXml> ToXml for Cow<'_, [T]>
where
    [T]: ToOwned,
{
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        self.as_ref().serialize(field, serializer)
    }
}

impl<'xml, T: FromXml<'xml>> FromXml<'xml> for Option<T> {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        T::matches(id, field)
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        <T>::deserialize(&mut into.value, field, deserializer)?;
        Ok(())
    }

    type Accumulator = OptionAccumulator<T, T::Accumulator>;
    const KIND: Kind = <T>::KIND;
}

/// Accumulator for deserializing `Option<T>` values
pub struct OptionAccumulator<T, A: Accumulate<T>> {
    value: A,
    marker: PhantomData<T>,
}

impl<T, A: Accumulate<T>> OptionAccumulator<T, A> {
    /// Get a mutable reference to the inner accumulator
    pub fn get_mut(&mut self) -> &mut A {
        &mut self.value
    }
}

impl<T, A: Accumulate<T>> Default for OptionAccumulator<T, A> {
    fn default() -> Self {
        Self {
            value: A::default(),
            marker: PhantomData,
        }
    }
}

impl<T, A: Accumulate<T>> Accumulate<Option<T>> for OptionAccumulator<T, A> {
    fn try_done(self, field: &'static str) -> Result<Option<T>, Error> {
        match self.value.try_done(field) {
            Ok(value) => Ok(Some(value)),
            Err(_) => Ok(None),
        }
    }
}

to_xml_for_number!(i8);
to_xml_for_number!(i16);
to_xml_for_number!(i32);
to_xml_for_number!(i64);
to_xml_for_number!(isize);
to_xml_for_number!(u8);
to_xml_for_number!(u16);
to_xml_for_number!(u32);
to_xml_for_number!(u64);
to_xml_for_number!(usize);
to_xml_for_number!(f32);
to_xml_for_number!(f64);

impl ToXml for bool {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        let value = match self {
            true => "true",
            false => "false",
        };

        DisplayToXml(&value).serialize(field, serializer)
    }
}

impl ToXml for String {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(&encode(self, serializer.in_attribute)?).serialize(field, serializer)
    }
}

impl ToXml for char {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        let mut tmp = [0u8; 4];
        DisplayToXml(&encode(
            &*self.encode_utf8(&mut tmp),
            serializer.in_attribute,
        )?)
        .serialize(field, serializer)
    }
}

impl ToXml for str {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(&encode(self, serializer.in_attribute)?).serialize(field, serializer)
    }
}

impl ToXml for Cow<'_, str> {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(&encode(self, serializer.in_attribute)?).serialize(field, serializer)
    }
}

impl<T: ToXml> ToXml for Option<T> {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        match self {
            Some(v) => v.serialize(field, serializer),
            None => Ok(()),
        }
    }

    fn present(&self) -> bool {
        self.is_some()
    }
}

impl<T: ToXml + ?Sized> ToXml for Box<T> {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        self.as_ref().serialize(field, serializer)
    }
}

impl<'xml, T: FromXml<'xml>> FromXml<'xml> for Box<T> {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        T::matches(id, field)
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let mut value = T::Accumulator::default();
        T::deserialize(&mut value, field, deserializer)?;
        *into = Some(Self::new(value.try_done(field)?));

        Ok(())
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = T::KIND;
}

fn encode(input: &str, attribute: bool) -> Result<Cow<'_, str>, Error> {
    let mut result = String::with_capacity(input.len());
    let mut last_end = 0;
    for (start, c) in input.char_indices() {
        let to = match c {
            '&' => "&amp;",
            '"' => "&quot;",
            '<' => "&lt;",
            '>' => "&gt;",
            '\'' => "&apos;",
            // Parsers turn line breaks into `\n` (XML 1.0 section 2.11)
            '\r' => "&#xD;",
            // And whitespace in attribute values into spaces (section 3.3.3)
            '\n' if attribute => "&#xA;",
            '\t' if attribute => "&#x9;",
            // Other characters that are not allowed in XML cannot be escaped either
            c if !valid_xml_character(&c) => {
                return Err(Error::UnexpectedValue(format!(
                    "character {c:?} is not allowed in XML"
                )));
            }
            _ => continue,
        };
        result.push_str(input.get(last_end..start).unwrap());
        result.push_str(to);
        last_end = start + 1;
    }

    if result.is_empty() {
        return Ok(Cow::Borrowed(input));
    }

    result.push_str(input.get(last_end..input.len()).unwrap());
    Ok(Cow::Owned(result))
}

impl<'xml, T: FromXml<'xml>> FromXml<'xml> for Vec<T> {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        T::matches(id, field)
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        let mut value = T::Accumulator::default();
        T::deserialize(&mut value, field, deserializer)?;
        into.push(value.try_done(field)?);
        Ok(())
    }

    type Accumulator = Self;
    const KIND: Kind = T::KIND;
}

impl<T: ToXml> ToXml for Vec<T> {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        self.as_slice().serialize(field, serializer)
    }
}

impl<T: ToXml> ToXml for [T] {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        for i in self {
            i.serialize(field, serializer)?;
        }

        Ok(())
    }
}

#[cfg(feature = "chrono")]
impl ToXml for DateTime<Utc> {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        let element = match field {
            Some(id) => {
                let element = serializer.write_start(id.name, id.ns, None::<Context<0>>)?;
                serializer.end_start()?;
                Some(element)
            }
            None => None,
        };

        serializer.write_str(&self.to_rfc3339())?;
        if let Some(element) = element {
            serializer.write_close(element)?;
        }

        Ok(())
    }
}

#[cfg(feature = "chrono")]
impl<'xml> FromXml<'xml> for DateTime<Utc> {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match DateTime::parse_from_rfc3339(value.as_ref()) {
            Ok(dt) if dt.timezone().utc_minus_local() == 0 => {
                *into = Some(dt.with_timezone(&Utc));
                Ok(())
            }
            _ => Err(Error::Other("invalid date/time".into())),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

#[cfg(feature = "chrono")]
impl ToXml for NaiveDateTime {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        let element = match field {
            Some(id) => {
                let element = serializer.write_start(id.name, id.ns, None::<Context<0>>)?;
                serializer.end_start()?;
                Some(element)
            }
            None => None,
        };

        serializer.write_str(&self.format("%Y-%m-%dT%H:%M:%S%.f"))?;
        if let Some(element) = element {
            serializer.write_close(element)?;
        }

        Ok(())
    }
}

#[cfg(feature = "chrono")]
impl<'xml> FromXml<'xml> for NaiveDateTime {
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match Self::parse_from_str(value.as_ref(), "%Y-%m-%dT%H:%M:%S%.f") {
            Ok(dt) => {
                *into = Some(dt);
                Ok(())
            }
            _ => Err(Error::Other("invalid date/time".into())),
        }
    }

    type Accumulator = Option<Self>;

    const KIND: Kind = Kind::Scalar;
}

#[cfg(feature = "chrono")]
impl ToXml for NaiveDate {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        let element = match field {
            Some(id) => {
                let element = serializer.write_start(id.name, id.ns, None::<Context<0>>)?;
                serializer.end_start()?;
                Some(element)
            }
            None => None,
        };

        serializer.write_str(&self)?;
        if let Some(element) = element {
            serializer.write_close(element)?;
        }

        Ok(())
    }
}

#[cfg(feature = "chrono")]
impl<'xml> FromXml<'xml> for NaiveDate {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match Self::parse_from_str(value.as_ref(), "%Y-%m-%d") {
            Ok(d) => {
                *into = Some(d);
                Ok(())
            }
            _ => Err(Error::Other("invalid date/time".into())),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

#[cfg(feature = "jiff")]
impl ToXml for Timestamp {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(self).serialize(field, serializer)
    }
}

#[cfg(feature = "jiff")]
impl<'xml> FromXml<'xml> for Timestamp {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match Self::from_str(value.as_ref()) {
            Ok(ts) => {
                *into = Some(ts);
                Ok(())
            }
            Err(_) => Err(Error::Other("invalid date/time".into())),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

#[cfg(feature = "jiff")]
impl ToXml for ZonedDateTime {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        // XML Schema has no syntax for time zone names, so emit only the offset
        let display = self.timestamp().display_with_offset(self.offset());
        DisplayToXml(&display).serialize(field, serializer)
    }
}

#[cfg(feature = "jiff")]
impl<'xml> FromXml<'xml> for ZonedDateTime {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        let err = || Error::Other("invalid date/time".into());
        let pieces = Pieces::parse(value.as_ref()).map_err(|_| err())?;
        let (Some(time), Some(offset)) = (pieces.time(), pieces.to_numeric_offset()) else {
            return Err(err());
        };

        let dt = pieces.date().to_datetime(time);
        match TimeZone::fixed(offset).to_zoned_datetime(dt) {
            Ok(zdt) => {
                *into = Some(zdt);
                Ok(())
            }
            Err(_) => Err(err()),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

#[cfg(feature = "jiff")]
impl ToXml for civil::DateTime {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(&self.strftime("%Y-%m-%dT%H:%M:%S%.f")).serialize(field, serializer)
    }
}

#[cfg(feature = "jiff")]
impl<'xml> FromXml<'xml> for civil::DateTime {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match Self::strptime("%Y-%m-%dT%H:%M:%S%.f", value.as_ref()) {
            Ok(dt) => {
                *into = Some(dt);
                Ok(())
            }
            Err(_) => Err(Error::Other("invalid date/time".into())),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

#[cfg(feature = "jiff")]
impl ToXml for civil::Date {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(&self.strftime("%Y-%m-%d")).serialize(field, serializer)
    }
}

#[cfg(feature = "jiff")]
impl<'xml> FromXml<'xml> for civil::Date {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let Some(value) = deserializer.take_str()? else {
            return Ok(());
        };

        match Self::strptime("%Y-%m-%d", value.as_ref()) {
            Ok(d) => {
                *into = Some(d);
                Ok(())
            }
            Err(_) => Err(Error::Other("invalid date/time".into())),
        }
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

impl<'xml> FromXml<'xml> for () {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        _: &'static str,
        _: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        *into = Some(());
        Ok(())
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

impl ToXml for IpAddr {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        DisplayToXml(self).serialize(field, serializer)
    }
}

impl<'xml> FromXml<'xml> for IpAddr {
    #[inline]
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool {
        match field {
            Some(field) => id == field,
            None => false,
        }
    }

    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error> {
        if into.is_some() {
            return Err(Error::DuplicateValue(field));
        }

        let mut value = None;
        FromXmlStr::<Self>::deserialize(&mut value, field, deserializer)?;
        if let Some(value) = value {
            *into = Some(value.0);
        }

        Ok(())
    }

    type Accumulator = Option<Self>;
    const KIND: Kind = Kind::Scalar;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_unicode() {
        let input = "Iñtërnâ&tiônàlizætiøn";
        assert_eq!(encode(input, false).unwrap(), "Iñtërnâ&amp;tiônàlizætiøn");
    }

    #[test]
    fn encode_whitespace() {
        let input = "a\r\nb\rc\td";
        assert_eq!(encode(input, false).unwrap(), "a&#xD;\nb&#xD;c\td");
        assert_eq!(encode(input, true).unwrap(), "a&#xD;&#xA;b&#xD;c&#x9;d");
    }

    #[test]
    fn encode_invalid() {
        for input in ["a\u{1}b", "\u{b}", "\u{1f}", "\u{fffe}", "\u{ffff}"] {
            assert!(encode(input, false).is_err(), "{input:?}");
            assert!(encode(input, true).is_err(), "{input:?}");
        }

        let input = "\t\n \u{7f}\u{85}\u{fffd}\u{10000}";
        assert_eq!(encode(input, false).unwrap(), input);
    }
}
