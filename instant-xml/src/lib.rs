//! A serde-like library for rigorous XML (de)serialization.
//!
//! instant-xml provides traits and derive macros for mapping XML to Rust types,
//! with full support for XML namespaces and zero-copy deserialization.
//!
//! # Quick Start
//!
//! ```
//! # use instant_xml::{FromXml, ToXml, from_str, to_string};
//! #[derive(Debug, PartialEq, FromXml, ToXml)]
//! struct Person {
//!     name: String,
//!     #[xml(attribute)]
//!     age: u32,
//! }
//!
//! let person = Person {
//!     name: "Alice".to_string(),
//!     age: 30,
//! };
//!
//! let xml = to_string(&person).unwrap();
//! assert_eq!(xml, r#"<Person age="30"><name>Alice</name></Person>"#);
//!
//! let deserialized: Person = from_str(&xml).unwrap();
//! assert_eq!(person, deserialized);
//! ```
//!
//! # `#[xml(...)]` attribute reference
//!
//! The `#[xml(...)]` attribute configures serialization and deserialization behavior
//! for the [`ToXml`] and [`FromXml`] derive macros.
//!
//! ## Container attributes
//!
//! Applied to structs and enums using `#[xml(...)]`:
//!
//! - **`rename = "name"`** - renames the root element
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   #[xml(rename = "custom-name")]
//!   struct MyStruct { }
//!
//!   assert_eq!(to_string(&MyStruct {}).unwrap(), "<custom-name />");
//!   ```
//!
//! - **`rename_all = "case"`** - transforms all field/variant names.
//!
//!   Supported cases: `"lowercase"`, `"UPPERCASE"`, `"PascalCase"`, `"camelCase"`,
//!   `"snake_case"`, `"SCREAMING_SNAKE_CASE"`, `"kebab-case"`, `"SCREAMING-KEBAB-CASE"`.
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   #[xml(rename_all = "camelCase")]
//!   struct MyStruct {
//!       field_one: String,
//!   }
//!
//!   let s = MyStruct { field_one: "value".to_string() };
//!   assert_eq!(to_string(&s).unwrap(), "<MyStruct><fieldOne>value</fieldOne></MyStruct>");
//!   ```
//!
//! - **`ns("uri")` or `ns("uri", prefix = "namespace")`** - configures XML namespaces
//!
//!   The first positional argument sets the namespace for the element. If the parent's namespace
//!   differs and no ancestors set a prefix for this namespace, a `xmlns="uri"` declaration is
//!   emitted on the element. If a prefix is declared for the namespace, it is used. Fields
//!   without their own `ns(...)` inherit the type's namespace.
//!
//!   Additional `prefix = "uri"` entries declare prefix mappings that are emitted as
//!   `xmlns:prefix="uri"` on the element. These prefixes can then be referenced by
//!   fields and child elements. Namespace URIs can be string literals or paths to constants.
//!   Prefix names may contain dashes and dots: `#[xml(ns(my-ns.v1 = "uri"))]`.
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   #[xml(ns("http://example.com"))]
//!   struct Root { }
//!
//!   assert_eq!(to_string(&Root {}).unwrap(), r#"<Root xmlns="http://example.com" />"#);
//!
//!   #[derive(ToXml)]
//!   #[xml(ns("http://example.com", xsi = XSI))]
//!   struct WithPrefix { }
//!
//!   assert_eq!(
//!       to_string(&WithPrefix {}).unwrap(),
//!       r#"<WithPrefix xmlns="http://example.com" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" />"#
//!   );
//!
//!   const XSI: &'static str = "http://www.w3.org/2001/XMLSchema-instance";
//!   ```
//!
//!   When a child struct has a different default namespace than its parent, a new `xmlns="..."` is
//!   emitted on the child element. Prefix declarations from the parent are inherited and not
//!   redeclared.
//!
//! - **`transparent`** *(structs only)* - inlines fields without wrapper element
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   #[xml(transparent)]
//!   struct Inline {
//!       foo: Foo,
//!       bar: Bar,
//!   }
//!
//!   #[derive(ToXml)]
//!   struct Foo { }
//!
//!   #[derive(ToXml)]
//!   struct Bar { }
//!
//!   let inline = Inline { foo: Foo {}, bar: Bar {} };
//!   assert_eq!(to_string(&inline).unwrap(), "<Foo /><Bar />");
//!   ```
//!
//! - **`scalar`** *(enums only)* - serializes variants as text content.
//!
//!   The enum must only have unit variants.
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!
//!   #[derive(ToXml)]
//!   struct Container {
//!       status: Status,
//!   }
//!
//!   #[derive(ToXml)]
//!   #[xml(scalar)]
//!   enum Status {
//!       Active,
//!       Inactive,
//!   }
//!
//!   let c = Container { status: Status::Active };
//!   assert_eq!(to_string(&c).unwrap(), "<Container><status>Active</status></Container>");
//!   ```
//!
//!   Variants can use `#[xml(rename = "...")]` or string/integer discriminants. The enum
//!   uses the namespace of the field it is used in; `ns(...)` is not allowed on the enum.
//!
//! - **`forward`** *(enums only)* - forwards to inner type's element name.
//!
//!   Each variant must contain exactly one unnamed field. Add `#[xml(borrow)]` to a variant
//!   whose inner type borrows from the input.
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!
//!   #[derive(ToXml)]
//!   #[xml(forward)]
//!   enum Message {
//!       Request(Request),
//!       Response(Response),
//!   }
//!
//!   #[derive(ToXml)]
//!   struct Request { }
//!
//!   #[derive(ToXml)]
//!   struct Response { }
//!
//!   let msg = Message::Request(Request {});
//!   assert_eq!(to_string(&msg).unwrap(), "<Request />");
//!   ```
//!
//! -**`force_prefix`** *(structs only)* - Always serialize a namespace prefix if one is set for this element's namespace.
//! Does not affect deserialization.
//!
//! ## Field attributes
//!
//! Applied to struct fields using `#[xml(...)]`:
//!
//! - **`attribute`** - (de)serializes as XML attribute instead of child element
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   struct Element {
//!       #[xml(attribute)]
//!       id: String,
//!   }
//!
//!   let elem = Element { id: "abc123".to_string() };
//!   assert_eq!(to_string(&elem).unwrap(), r#"<Element id="abc123" />"#);
//!   ```
//!
//! - **`direct`** - field contains element's direct text content
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   struct Paragraph {
//!       #[xml(attribute)]
//!       lang: String,
//!       #[xml(direct)]
//!       text: String,
//!   }
//!
//!   let p = Paragraph { lang: "en".to_string(), text: "Hello".to_string() };
//!   assert_eq!(to_string(&p).unwrap(), r#"<Paragraph lang="en">Hello</Paragraph>"#);
//!   ```
//!
//! - **`rename = "name"`** - renames the field's element or attribute name
//!
//! - **`ns("uri")`** - sets namespace for this specific field
//!
//!   Like the container-level attribute, this supports both string literals and constant
//!   paths. How the namespace is serialized depends on whether it matches a prefix
//!   declared on the container:
//!
//!   - If the URI matches a declared prefix, the field is serialized with that prefix
//!     (`<bar:field>`).
//!   - If the URI does not match any declared prefix, a `xmlns="uri"` is emitted
//!     directly on the field's element.
//!   - Fields without `ns(...)` inherit the container's namespace.
//!
//!   For `attribute` fields, the namespace must reference a URI that has a declared
//!   prefix (XML attributes cannot use unprefixed default namespaces).
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   const BAZ: &str = "http://baz.example.com";
//!
//!   #[derive(ToXml)]
//!   #[xml(ns("http://example.com", bar = BAZ))]
//!   struct Example {
//!       plain: bool,                // inherits default ns "http://example.com"
//!       #[xml(ns(BAZ))]
//!       prefixed: String,           // matches prefix "bar", serialized as <bar:prefixed>
//!       #[xml(ns("http://other"))]
//!       direct: i32,                // no matching prefix, emits xmlns="http://other"
//!   }
//!
//!   assert_eq!(
//!       to_string(&Example { plain: true, prefixed: "val".into(), direct: 1 }).unwrap(),
//!       concat!(
//!           r#"<Example xmlns="http://example.com" xmlns:bar="http://baz.example.com">"#,
//!           "<plain>true</plain>",
//!           "<bar:prefixed>val</bar:prefixed>",
//!           r#"<direct xmlns="http://other">1</direct>"#,
//!           "</Example>",
//!       ),
//!   );
//!   ```
//!
//! - **`serialize_with = "path"`** - custom serialization function with signature:
//!
//!   ```
//!   # use instant_xml::{Error, Serializer, ToXml, to_string};
//!   # use std::fmt;
//!   #[derive(ToXml)]
//!   struct Config {
//!       #[xml(serialize_with = "serialize_custom")]
//!       count: u32,
//!   }
//!
//!   fn serialize_custom<W: fmt::Write + ?Sized>(
//!       value: &u32,
//!       serializer: &mut Serializer<'_, W>,
//!   ) -> Result<(), Error> {
//!       serializer.write_str(&format!("value: {}", value))?;
//!       Ok(())
//!   }
//!
//!   let config = Config { count: 42 };
//!   assert_eq!(to_string(&config).unwrap(), "<Config>value: 42</Config>");
//!   ```
//!
//! - **`skip_serializing_if = "path"`** - skips serializing the field if the given function
//!   returns `true`. The function must be callable as `fn(&T) -> bool`, where `T` is the
//!   field's type. Does not affect deserialization.
//!
//!   ```
//!   # use instant_xml::{ToXml, to_string};
//!   #[derive(ToXml)]
//!   struct Item {
//!       #[xml(attribute, skip_serializing_if = "String::is_empty")]
//!       label: String,
//!       #[xml(skip_serializing_if = "is_zero")]
//!       count: u32,
//!   }
//!
//!   fn is_zero(value: &u32) -> bool {
//!       *value == 0
//!   }
//!
//!   let item = Item { label: String::new(), count: 3 };
//!   assert_eq!(to_string(&item).unwrap(), "<Item><count>3</count></Item>");
//!   ```
//!
//! - **`deserialize_with = "path"`** - custom deserialization function with signature:
//!
//!   ```
//!   # use instant_xml::{Deserializer, Error, FromXml, from_str};
//!   #[derive(FromXml, PartialEq, Debug)]
//!   struct Config {
//!       #[xml(deserialize_with = "deserialize_bool")]
//!       enabled: bool,
//!   }
//!
//!   fn deserialize_bool<'xml>(
//!       accumulator: &mut <bool as FromXml<'xml>>::Accumulator,
//!       field: &'static str,
//!       deserializer: &mut Deserializer<'_, 'xml>,
//!   ) -> Result<(), Error> {
//!       if accumulator.is_some() {
//!           return Err(Error::DuplicateValue(field));
//!       }
//!
//!       let Some(s) = deserializer.take_str()? else {
//!           return Ok(());
//!       };
//!
//!       *accumulator = Some(match s.as_ref() {
//!           "yes" => true,
//!           "no" => false,
//!           other => return Err(Error::UnexpectedValue(
//!               format!("expected 'yes' or 'no', got '{}'", other)
//!           )),
//!       });
//!
//!       deserializer.ignore()?;
//!       Ok(())
//!   }
//!
//!   let xml = "<Config><enabled>yes</enabled></Config>";
//!   let config = from_str::<Config>(xml).unwrap();
//!   assert_eq!(config.enabled, true);
//!   ```
//!
//! - **`borrow`** - Borrows from input during deserialization. Automatically applies to
//!   top-level `&str` and `&[u8]` fields. Useful for `Cow<str>` and similar types.
//!
//!   ```
//!   # use instant_xml::{FromXml, from_str};
//!   # use std::borrow::Cow;
//!   #[derive(FromXml, PartialEq, Debug)]
//!   struct Borrowed<'a> {
//!       #[xml(borrow)]
//!       text: Cow<'a, str>,
//!   }
//!
//!   let xml = "<Borrowed><text>Hello</text></Borrowed>";
//!   let parsed = from_str::<Borrowed>(xml).unwrap();
//!   assert_eq!(parsed.text, "Hello");
//!   ```

use std::{borrow::Cow, error::Error as StdError, fmt};

pub use macros::{FromXml, ToXml};

pub mod de;
mod impls;
pub use de::Deserializer;
pub use impls::{OptionAccumulator, display_to_xml, from_xml_str};
pub mod ser;
pub use ser::Serializer;
mod any_element;
pub use any_element::{AnyAttribute, AnyElement};

/// Serialize a type to XML
pub trait ToXml {
    /// Serialize this value to XML using the provided serializer
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error>;

    /// Check if this value should be serialized
    ///
    /// Returns `false` for absent optional values, `true` otherwise.
    fn present(&self) -> bool {
        true
    }
}

impl<T: ToXml + ?Sized> ToXml for &T {
    fn serialize<W: fmt::Write + ?Sized>(
        &self,
        field: Option<Id<'_>>,
        serializer: &mut Serializer<'_, W>,
    ) -> Result<(), Error> {
        (*self).serialize(field, serializer)
    }
}

/// Deserialize a type from XML
pub trait FromXml<'xml>: Sized {
    /// Check if an element or attribute matches this type
    fn matches(id: Id<'_>, field: Option<Id<'_>>) -> bool;

    /// Deserialize from XML into an accumulator
    fn deserialize<'cx>(
        into: &mut Self::Accumulator,
        field: &'static str,
        deserializer: &mut Deserializer<'cx, 'xml>,
    ) -> Result<(), Error>;

    /// The accumulator type used during deserialization
    type Accumulator: Accumulate<Self>;
    /// The kind of XML node this type represents
    const KIND: Kind;
}

/// Accumulate values during deserialization
///
/// A type implementing `Accumulate<T>` is used to accumulate a value of type `T`.
pub trait Accumulate<T>: Default {
    /// Convert the accumulator into the final value, or return an error
    fn try_done(self, field: &'static str) -> Result<T, Error>;
}

impl<T> Accumulate<T> for Option<T> {
    fn try_done(self, field: &'static str) -> Result<T, Error> {
        self.ok_or(Error::MissingValue(field))
    }
}

impl<T> Accumulate<Self> for Vec<T> {
    fn try_done(self, _: &'static str) -> Result<Self, Error> {
        Ok(self)
    }
}

impl<'a, T> Accumulate<Cow<'a, [T]>> for Vec<T>
where
    [T]: ToOwned<Owned = Self>,
{
    fn try_done(self, _: &'static str) -> Result<Cow<'a, [T]>, Error> {
        Ok(Cow::Owned(self))
    }
}

impl<T> Accumulate<Self> for Option<T> {
    fn try_done(self, _: &'static str) -> Result<Self, Error> {
        Ok(self)
    }
}

/// Deserialize a type from an XML string
///
/// This is a convenience function that creates a `Deserializer` and calls `deserialize()`.
pub fn from_str<'xml, T: FromXml<'xml>>(input: &'xml str) -> Result<T, Error> {
    Deserializer::new(input)?.deserialize()
}

/// Serialize a value to an XML string
pub fn to_string(value: &(impl ToXml + ?Sized)) -> Result<String, Error> {
    let mut output = String::new();
    to_writer(value, &mut output)?;
    Ok(output)
}

/// Serialize a value to an XML writer
pub fn to_writer(
    value: &(impl ToXml + ?Sized),
    output: &mut (impl fmt::Write + ?Sized),
) -> Result<(), Error> {
    value.serialize(None, &mut Serializer::new(output))
}

/// Marker trait for types that can be deserialized with any lifetime
pub trait FromXmlOwned: for<'xml> FromXml<'xml> {}

impl<T> FromXmlOwned for T where T: for<'xml> FromXml<'xml> {}

/// Errors that can occur during XML serialization and deserialization
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// Error formatting output
    Format(fmt::Error),
    /// Invalid XML entity encountered
    InvalidEntity(String),
    /// Error parsing XML
    Parse {
        /// What is wrong with the input
        reason: &'static str,
        /// Byte offset into the input at which the error was found
        offset: usize,
    },
    /// Other error
    Other(String),
    /// Unexpected end of XML stream
    UnexpectedEndOfStream,
    /// Unexpected value encountered
    UnexpectedValue(String),
    /// Unexpected XML tag
    UnexpectedTag(String),
    /// Expected tag but none found
    MissingTag,
    /// Required field has no value
    MissingValue(&'static str),
    /// Unexpected XML token
    UnexpectedToken(String),
    /// Unknown namespace prefix
    UnknownPrefix(String),
    /// Unexpected XML node type
    UnexpectedNode(String),
    /// Internal state error
    UnexpectedState(&'static str),
    /// Expected a scalar value but found an element
    ExpectedScalar(String),
    /// Field value appears more than once
    DuplicateValue(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(_) => write!(f, "format error"),
            Self::InvalidEntity(entity) => write!(f, "invalid entity: {entity}"),
            Self::Parse { reason, offset } => write!(f, "parse error at byte {offset}: {reason}"),
            Self::Other(msg) => write!(f, "other: {msg}"),
            Self::UnexpectedEndOfStream => f.write_str("unexpected end of stream"),
            Self::UnexpectedValue(value) => write!(f, "unexpected value: '{value}'"),
            Self::UnexpectedTag(tag) => write!(f, "unexpected tag: {tag}"),
            Self::MissingTag => f.write_str("missing tag"),
            Self::MissingValue(field) => write!(f, "missing value: {field}"),
            Self::UnexpectedToken(token) => write!(f, "unexpected token: {token}"),
            Self::UnknownPrefix(prefix) => write!(f, "unknown prefix: {prefix}"),
            Self::UnexpectedNode(node) => write!(f, "unexpected node: {node}"),
            Self::UnexpectedState(state) => write!(f, "unexpected state: {state}"),
            Self::ExpectedScalar(found) => write!(f, "expected scalar, found {found}"),
            Self::DuplicateValue(field) => write!(f, "duplicate value for {field}"),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Format(err) => Some(err),
            _ => None,
        }
    }
}

impl From<fmt::Error> for Error {
    fn from(err: fmt::Error) -> Self {
        Self::Format(err)
    }
}

/// The kind of XML node a type represents
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Kind {
    /// A scalar value (text content or attribute)
    Scalar,
    /// An XML element
    Element,
}

/// Identifier for an XML element or attribute with namespace
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Id<'a> {
    /// The namespace URI
    pub ns: &'a str,
    /// The local name
    pub name: &'a str,
}

/// Valid character ranges per <https://www.w3.org/TR/xml/#NT-Char>
fn valid_xml_character(c: &char) -> bool {
    matches!(c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}
