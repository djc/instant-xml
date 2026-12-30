//! XML deserialization support code

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::mem;
use std::ops::{Deref, DerefMut};
use std::str::{self, FromStr};

use crate::impls::{CowStrAccumulator, OptionAccumulator};
use crate::{Accumulate, Error, FromXml, Id, valid_xml_character};

/// XML deserializer for iterating over nodes in an element
pub struct Deserializer<'cx, 'xml> {
    parent: Element<'xml>,
    level: usize,
    done: bool,
    node: Option<Node<'xml>>,
    context: Mut<'cx, Context<'xml>>,
}

impl<'cx, 'xml> Deserializer<'cx, 'xml> {
    /// Create a new `Deserializer` from the given XML input string
    ///
    /// Errors if the input is empty or does not start with an opening element.
    pub fn new(input: &'xml str) -> Result<Self, Error> {
        let mut context = Mut::Owned(Context::new(input));
        let parent = match context.next() {
            Some(result) => match result? {
                Node::Open(element) => element,
                _ => return Err(Error::UnexpectedState("first node does not open element")),
            },
            None => return Err(Error::UnexpectedEndOfStream),
        };

        Ok(Self::with_context(parent, context))
    }

    /// Create a nested deserializer for a child element
    pub fn nested<'a>(&'a mut self, element: Element<'xml>) -> Deserializer<'a, 'xml>
    where
        'cx: 'a,
    {
        Deserializer::with_context(element, self.context.borrow())
    }

    fn with_context(parent: Element<'xml>, context: Mut<'cx, Context<'xml>>) -> Self {
        let level = context.stack.len();
        Self {
            parent,
            level,
            done: false,
            node: None,
            context,
        }
    }

    /// Override default limits for this deserializer
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.context.limits = limits;
        self
    }

    /// Deserialize a value of type `T` from the deserializer's XML input
    ///
    /// Errors if anything other than whitespace and comments follows the root element.
    pub fn deserialize<T: FromXml<'xml>>(&mut self) -> Result<T, Error> {
        let id = self.context.element_id(&self.parent)?;
        if !T::matches(id, None) {
            return Err(Error::UnexpectedValue(match id.ns.is_empty() {
                true => format!("unexpected root element {:?}", id.name),
                false => format!(
                    "unexpected root element {:?} in namespace {:?}",
                    id.name, id.ns
                ),
            }));
        }

        let mut value = T::Accumulator::default();
        T::deserialize(&mut value, "<root element>", self)?;
        self.ignore()?;

        // After the root element, the tokenizer only yields errors
        let trailing = match self.context.stack.is_empty() {
            true => self.context.next(),
            false => None,
        };

        match trailing {
            Some(Err(error)) => Err(error),
            Some(Ok(node)) => Err(Error::UnexpectedNode(format!("{node:?}"))),
            None => value.try_done("<root element>"),
        }
    }

    /// Skip all remaining nodes in the current element
    pub fn ignore(&mut self) -> Result<(), Error> {
        loop {
            match self.next() {
                Some(Err(e)) => return Err(e),
                Some(Ok(Node::Open(element))) => {
                    let mut nested = self.nested(element);
                    nested.ignore()?;
                }
                Some(_) => continue,
                None => return Ok(()),
            }
        }
    }

    /// Create a deserializer that will yield only the given node
    pub fn for_node<'a>(&'a mut self, node: Node<'xml>) -> Deserializer<'a, 'xml>
    where
        'cx: 'a,
    {
        Deserializer {
            parent: self.parent,
            level: self.level,
            done: self.done,
            node: Some(node),
            context: self.context.borrow(),
        }
    }

    /// Extract a string value from the current node
    ///
    /// Consumes a text node or attribute value, returning the content as a string.
    pub fn take_str(&mut self) -> Result<Option<Cow<'xml, str>>, Error> {
        loop {
            match self.next() {
                Some(Ok(Node::AttributeValue(s))) => return Ok(Some(s)),
                Some(Ok(Node::Text(s))) => return Ok(Some(s)),
                Some(Ok(Node::Attribute(_))) => continue,
                Some(Ok(node)) => return Err(Error::ExpectedScalar(format!("{node:?}"))),
                Some(Err(e)) => return Err(e),
                None => return Ok(None),
            }
        }
    }

    /// Get the identifier of the parent element
    pub fn parent(&self) -> Id<'xml> {
        Id {
            ns: match self.parent.prefix {
                Some(ns) => self.context.lookup(ns).unwrap(),
                None => self.context.default_ns(),
            },
            name: self.parent.local,
        }
    }

    pub fn namespace(&self, prefix: &str) -> Option<&'xml str> {
        self.context.lookup(prefix)
    }

    /// Get the identifier of an element (name and namespace)
    #[inline]
    pub fn element_id(&self, element: &Element<'xml>) -> Result<Id<'xml>, Error> {
        self.context.element_id(element)
    }

    /// Get the identifier of an attribute (name and namespace)
    #[inline]
    pub fn attribute_id(&self, attr: &Attribute<'xml>) -> Result<Id<'xml>, Error> {
        self.context.attribute_id(attr)
    }
}

impl<'xml> Iterator for Deserializer<'_, 'xml> {
    type Item = Result<Node<'xml>, Error>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }

        if let Some(node) = self.node.take() {
            self.done = true;
            return Some(Ok(node));
        }

        match self.context.next() {
            Some(Ok(Node::Close { .. })) => {}
            item => return item,
        }

        // `Context` has already checked that the name matches the element it closes
        if self.context.stack.len() == self.level - 1 {
            self.done = true;
            return None;
        }

        Some(Err(Error::UnexpectedState("close element mismatch")))
    }
}

struct Context<'xml> {
    input: &'xml str,
    pos: usize,
    root: bool,
    stack: Vec<Level<'xml>>,
    /// Attributes of the element that was last opened, yielded starting from `next`
    attributes: Vec<Attribute<'xml>>,
    next: usize,
    /// Whether the element that was last opened is empty, and so must still be closed
    empty: bool,
    limits: Limits,
}

impl<'xml> Context<'xml> {
    fn new(input: &'xml str) -> Self {
        Self {
            input,
            pos: match input.starts_with('\u{feff}') {
                true => 3,
                false => 0,
            },
            root: false,
            stack: Vec::new(),
            attributes: Vec::new(),
            next: 0,
            empty: false,
            limits: Limits::default(),
        }
    }

    fn open(&mut self) -> Result<Node<'xml>, Error> {
        if self.stack.len() >= self.limits.max_levels {
            return Err(Error::Other(
                "maximum number of nested element levels exceeded".to_owned(),
            ));
        } else if self.stack.is_empty() && self.root {
            return Err(self.error("element after root element"));
        }

        self.root = true;
        self.attributes.clear();
        self.next = 0;
        self.pos += 1;
        let start = self.pos;
        let (prefix, local) = self.qname()?;
        let mut level = Level {
            name: &self.input[start..self.pos],
            local,
            prefix,
            default_ns: None,
            prefixes: BTreeMap::new(),
        };

        let bytes = self.input.as_bytes();
        self.empty = loop {
            let space = self.skip_spaces();
            match bytes.get(self.pos) {
                Some(b'>') => {
                    self.pos += 1;
                    break false;
                }
                Some(b'/') => {
                    self.pos += 1;
                    self.expect(b'>')?;
                    break true;
                }
                Some(_) if space => {}
                Some(_) => return Err(self.error("expected whitespace before attribute")),
                None => return Err(Error::UnexpectedEndOfStream),
            }

            let (prefix, local) = self.qname()?;
            self.skip_spaces();
            self.expect(b'=')?;
            self.skip_spaces();
            let (value, entity) = self.value()?;
            match (prefix, local) {
                (None, "xmlns") => level.default_ns = Some(value),
                (Some("xmlns"), _) => {
                    if level.prefixes.len() >= self.limits.max_ns_declarations {
                        return Err(Error::Other(
                            "maximum number of namespace declarations exceeded".to_owned(),
                        ));
                    }

                    level.prefixes.insert(local, value);
                }
                _ => {
                    if self.attributes.len() >= self.limits.max_attributes {
                        return Err(Error::Other(
                            "maximum number of attributes exceeded".to_owned(),
                        ));
                    }

                    self.attributes.push(Attribute {
                        prefix,
                        local,
                        value: match entity {
                            true => decode(value)?,
                            false => Cow::Borrowed(value),
                        },
                    });
                }
            }
        };

        let element = Element {
            local,
            prefix,
            default_ns: level.default_ns,
        };

        self.stack.push(level);
        Ok(Node::Open(element))
    }

    fn close(&mut self) -> Result<Node<'xml>, Error> {
        self.pos += 2;
        // Fast path: the name of the innermost open element, directly followed by `>`
        if let Some(level) = self.stack.last() {
            let rest = &self.input.as_bytes()[self.pos..];
            let name = level.name.as_bytes();
            if rest.starts_with(name) && rest.get(name.len()) == Some(&b'>') {
                self.pos += name.len() + 1;
                let (prefix, local) = (level.prefix, level.local);
                self.stack.pop();
                return Ok(Node::Close { prefix, local });
            }
        }

        let (prefix, local) = self.qname()?;
        self.skip_spaces();
        self.expect(b'>')?;

        let Some(level) = self.stack.pop() else {
            return Err(Error::UnexpectedState("closing element without parent"));
        };

        match local == level.local && prefix == level.prefix {
            true => Ok(Node::Close { prefix, local }),
            false => Err(Error::UnexpectedState("close element mismatch")),
        }
    }

    /// Parse the XML declaration: a version, then optionally an encoding and standalone status
    fn declaration(&mut self) -> Result<(), Error> {
        self.pos += 5;
        let mut seen = 0;
        loop {
            let space = self.skip_spaces();
            if seen > 0 && self.input[self.pos..].starts_with("?>") {
                self.pos += 2;
                return Ok(());
            } else if !space {
                return Err(self.error("invalid XML declaration"));
            }

            let name = self.name()?;
            self.skip_spaces();
            self.expect(b'=')?;
            self.skip_spaces();
            let (value, _) = self.value()?;
            let valid = match (name, seen) {
                ("version", 0) => value.strip_prefix("1.").is_some_and(|minor| {
                    !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit())
                }),
                ("encoding", 1) => {
                    value.starts_with(|c: char| c.is_ascii_alphabetic())
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                }
                ("standalone", 1 | 2) => matches!(value, "yes" | "no"),
                _ => false,
            };

            if !valid {
                return Err(self.error("invalid XML declaration"));
            }

            seen = match name {
                "version" => 1,
                "encoding" => 2,
                _ => 3,
            };
        }
    }

    /// Parse character data up to the next markup
    ///
    /// Yields `None` for whitespace outside of the root element.
    fn text(&mut self) -> Result<Option<Cow<'xml, str>>, Error> {
        let bytes = self.input.as_bytes();
        let start = self.pos;
        let mut entity = false;
        loop {
            let scan = bytes[self.pos..]
                .iter()
                .position(|&b| CLASSES[b as usize] & TEXT != 0);
            let Some(offset) = scan else {
                self.pos = bytes.len();
                break;
            };

            self.pos += offset;
            match bytes[self.pos] {
                b'<' => break,
                b'&' => entity = true,
                b'>' if bytes[start..self.pos].ends_with(b"]]") => {
                    return Err(self.error("']]>' in text"));
                }
                b'>' => {}
                _ => self.check_char()?,
            }
            self.pos += 1;
        }

        let text = &self.input[start..self.pos];
        if !self.stack.is_empty() {
            return match entity {
                true => decode(text).map(Some),
                false => Ok(Some(Cow::Borrowed(text))),
            };
        }

        match text.bytes().all(|b| CLASSES[b as usize] & SPACE != 0) {
            true => Ok(None),
            false => Err(self.error("text outside of root element")),
        }
    }

    /// Parse a quoted attribute value, also yielding whether it contains any entities
    fn value(&mut self) -> Result<(&'xml str, bool), Error> {
        let bytes = self.input.as_bytes();
        let quote = match bytes.get(self.pos) {
            Some(&quote @ (b'"' | b'\'')) => quote,
            Some(_) => return Err(self.error("expected quote")),
            None => return Err(Error::UnexpectedEndOfStream),
        };

        self.pos += 1;
        let start = self.pos;
        let mut entity = false;
        loop {
            let scan = bytes[self.pos..]
                .iter()
                .position(|&b| CLASSES[b as usize] & VALUE != 0);
            let Some(offset) = scan else {
                return Err(Error::UnexpectedEndOfStream);
            };

            self.pos += offset;
            match bytes[self.pos] {
                b if b == quote => break,
                b'"' | b'\'' => {}
                b'&' => entity = true,
                b'<' => return Err(self.error("'<' in attribute value")),
                _ => self.check_char()?,
            }
            self.pos += 1;
        }

        let value = &self.input[start..self.pos];
        self.pos += 1;
        Ok((value, entity))
    }

    fn comment(&mut self) -> Result<(), Error> {
        let start = self.pos + 4;
        let Some(len) = self.input[start..].find("--") else {
            return Err(Error::UnexpectedEndOfStream);
        };

        let end = start + len;
        if self.input.as_bytes().get(end + 2) != Some(&b'>') {
            return Err(self.error("'--' in comment"));
        }

        self.check_chars(start, end)?;
        self.pos = end + 3;
        Ok(())
    }

    fn cdata(&mut self) -> Result<Node<'xml>, Error> {
        let start = self.pos + 9;
        let Some(len) = self.input[start..].find("]]>") else {
            return Err(Error::UnexpectedEndOfStream);
        };

        let end = start + len;
        self.check_chars(start, end)?;
        self.pos = end + 3;
        Ok(Node::Text(Cow::Borrowed(&self.input[start..end])))
    }

    /// Parse a qualified name into its prefix and local name
    fn qname(&mut self) -> Result<(Option<&'xml str>, &'xml str), Error> {
        let name = self.name()?;
        if self.input.as_bytes().get(self.pos) != Some(&b':') {
            return Ok((None, name));
        }

        self.pos += 1;
        Ok((Some(name), self.name()?))
    }

    /// Parse a name that does not contain a colon
    fn name(&mut self) -> Result<&'xml str, Error> {
        let bytes = self.input.as_bytes();
        let start = self.pos;
        let mut pos = start;
        match bytes.get(pos) {
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'_') => pos += 1,
            Some(128..) if self.input[pos..].starts_with(name_start_char) => {}
            _ => return Err(self.error("invalid name")),
        }

        loop {
            match bytes.get(pos) {
                Some(&b) if CLASSES[b as usize] & NAME != 0 => pos += 1,
                Some(128..) => match self.input[pos..].chars().next() {
                    Some(c) if name_char(c) => pos += c.len_utf8(),
                    _ => break,
                },
                _ => break,
            }
        }

        self.pos = pos;
        Ok(&self.input[start..pos])
    }

    fn check_chars(&mut self, start: usize, end: usize) -> Result<(), Error> {
        let bytes = self.input.as_bytes();
        for pos in start..end {
            if CLASSES[bytes[pos] as usize] & INVALID != 0 {
                self.pos = pos;
                self.check_char()?;
            }
        }

        Ok(())
    }

    /// Check that the character at the current position is allowed in XML
    ///
    /// Only called for bytes that might start a forbidden character: control characters
    /// other than whitespace and the first byte of the non-characters U+FFFE and U+FFFF.
    fn check_char(&self) -> Result<(), Error> {
        match &self.input.as_bytes()[self.pos..] {
            [0xef, 0xbf, 0xbe | 0xbf, ..] | [..b' ', ..] => Err(self.error("invalid character")),
            _ => Ok(()),
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), Error> {
        match self.input.as_bytes().get(self.pos) {
            Some(&b) if b == byte => {
                self.pos += 1;
                Ok(())
            }
            Some(_) => Err(self.error("unexpected character")),
            None => Err(Error::UnexpectedEndOfStream),
        }
    }

    fn skip_spaces(&mut self) -> bool {
        let start = self.pos;
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.input.as_bytes().get(self.pos) {
            self.pos += 1;
        }

        self.pos != start
    }

    fn error(&self, reason: &'static str) -> Error {
        Error::Parse {
            reason,
            offset: self.pos,
        }
    }

    #[inline]
    fn element_id(&self, element: &Element<'xml>) -> Result<Id<'xml>, Error> {
        Ok(Id {
            ns: match (element.default_ns, element.prefix) {
                (_, Some(prefix)) => match self.lookup(prefix) {
                    Some(ns) => ns,
                    None => return Err(Error::UnknownPrefix(prefix.to_owned())),
                },
                (Some(ns), None) => ns,
                (None, None) => self.default_ns(),
            },
            name: element.local,
        })
    }

    #[inline]
    fn attribute_id(&self, attr: &Attribute<'xml>) -> Result<Id<'xml>, Error> {
        Ok(Id {
            ns: match attr.prefix {
                Some(ns) => self
                    .lookup(ns)
                    .ok_or_else(|| Error::UnknownPrefix(ns.to_owned()))?,
                None => "",
            },
            name: attr.local,
        })
    }

    fn default_ns(&self) -> &'xml str {
        self.stack
            .iter()
            .rev()
            .find_map(|level| level.default_ns)
            .unwrap_or("")
    }

    fn lookup(&self, prefix: &str) -> Option<&'xml str> {
        // The prefix xml is by definition bound to the namespace
        // name http://www.w3.org/XML/1998/namespace
        // See https://www.w3.org/TR/xml-names/#ns-decl
        if prefix == "xml" {
            return Some("http://www.w3.org/XML/1998/namespace");
        }

        self.stack
            .iter()
            .rev()
            .find_map(|level| level.prefixes.get(prefix).copied())
    }
}

impl<'xml> Iterator for Context<'xml> {
    type Item = Result<Node<'xml>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(attr) = self.attributes.get_mut(self.next) {
            self.next += 1;
            return Some(Ok(Node::Attribute(Attribute {
                prefix: attr.prefix,
                local: attr.local,
                value: mem::take(&mut attr.value),
            })));
        }

        if self.empty {
            self.empty = false;
            let level = self.stack.pop()?;
            return Some(Ok(Node::Close {
                prefix: level.prefix,
                local: level.local,
            }));
        }

        let item = loop {
            let rest = &self.input.as_bytes()[self.pos..];
            break match rest {
                [] if self.stack.is_empty() => None,
                [] => Some(Err(Error::UnexpectedEndOfStream)),
                [b'<', b'/', ..] => Some(self.close()),
                [b'<', b'!', ..] if rest.starts_with(b"<!--") => match self.comment() {
                    Ok(()) => continue,
                    Err(error) => Some(Err(error)),
                },
                [b'<', b'!', ..] if rest.starts_with(b"<![CDATA[") && !self.stack.is_empty() => {
                    Some(self.cdata())
                }
                [b'<', b'?', ..]
                    if rest.starts_with(b"<?xml ")
                        && matches!(&self.input[..self.pos], "" | "\u{feff}") =>
                {
                    match self.declaration() {
                        Ok(()) => continue,
                        Err(error) => Some(Err(error)),
                    }
                }
                [b'<', b'!' | b'?', ..] => Some(Err(self.error("unsupported markup"))),
                [b'<', ..] => Some(self.open()),
                _ => match self.text() {
                    Ok(Some(text)) => Some(Ok(Node::Text(text))),
                    Ok(None) => continue,
                    Err(error) => Some(Err(error)),
                },
            };
        };

        // An error might leave the state inconsistent, so stop tokenizing
        if let Some(Err(_)) = &item {
            self.pos = self.input.len();
            self.attributes.clear();
        }

        item
    }
}

/// Valid non-ASCII name characters per <https://www.w3.org/TR/xml/#NT-NameChar>
fn name_char(c: char) -> bool {
    name_start_char(c) || matches!(c, '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// Valid non-ASCII name start characters per <https://www.w3.org/TR/xml/#NT-NameStartChar>
fn name_start_char(c: char) -> bool {
    matches!(
        c,
        '\u{C0}'..='\u{D6}'
            | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}'
            | '\u{370}'..='\u{37D}'
            | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}'
            | '\u{2070}'..='\u{218F}'
            | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}'
            | '\u{F900}'..='\u{FDCF}'
            | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}'
    )
}

/// Classes for each byte value, as a combination of the flags below
const CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut i = 0;
    while i < 256 {
        classes[i] = match i as u8 {
            b' ' | b'\t' | b'\n' | b'\r' => SPACE,
            b'<' | b'&' => TEXT | VALUE,
            b'>' => TEXT,
            b'"' | b'\'' => VALUE,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' => NAME,
            ..b' ' | 0xef => TEXT | VALUE | INVALID,
            _ => 0,
        };
        i += 1;
    }
    classes
};

/// Bytes that need a closer look in text
const TEXT: u8 = 1;
/// Bytes that need a closer look in attribute values
const VALUE: u8 = 1 << 1;
/// ASCII bytes that are allowed in names
const NAME: u8 = 1 << 2;
/// Whitespace
const SPACE: u8 = 1 << 3;
/// Bytes that might start a character that is not allowed in XML
const INVALID: u8 = 1 << 4;

/// Deserialize a borrowed `Cow<str>` value
///
/// Helper function for deserializing `Cow<str>` with zero-copy borrowing from the input.
pub fn borrow_cow_str<'a, 'xml: 'a>(
    into: &mut CowStrAccumulator<'xml, 'a>,
    field: &'static str,
    deserializer: &mut Deserializer<'_, 'xml>,
) -> Result<(), Error> {
    if into.inner.is_some() {
        return Err(Error::DuplicateValue(field));
    }

    into.inner = Some(take_borrowed_str(deserializer)?);
    Ok(())
}

/// Deserialize a borrowed `Option<Cow<str>>` value
///
/// Helper function for deserializing `Option<Cow<str>>` with zero-copy borrowing from the input.
/// An empty element yields `Some("")`, like the non-borrowing implementation.
pub fn borrow_option_cow_str<'a, 'xml: 'a>(
    into: &mut OptionAccumulator<Cow<'a, str>, CowStrAccumulator<'xml, 'a>>,
    field: &'static str,
    deserializer: &mut Deserializer<'_, 'xml>,
) -> Result<(), Error> {
    let into = into.get_mut();
    if into.inner.is_some() {
        return Err(Error::DuplicateValue(field));
    }

    into.inner = Some(take_borrowed_str(deserializer)?);
    Ok(())
}

/// Deserialize a borrowed `Vec<Cow<str>>` value
///
/// Helper function for deserializing `Vec<Cow<str>>` with zero-copy borrowing from the input.
/// Each call appends one value. An empty element appends `""`, like the non-borrowing
/// implementation.
pub fn borrow_vec_cow_str<'a, 'xml: 'a>(
    into: &mut Vec<Cow<'a, str>>,
    _: &'static str,
    deserializer: &mut Deserializer<'_, 'xml>,
) -> Result<(), Error> {
    into.push(take_borrowed_str(deserializer)?);
    Ok(())
}

fn take_borrowed_str<'xml>(
    deserializer: &mut Deserializer<'_, 'xml>,
) -> Result<Cow<'xml, str>, Error> {
    let value = deserializer.take_str()?.unwrap_or(Cow::Borrowed(""));
    deserializer.ignore()?;
    Ok(value)
}

fn decode(input: &str) -> Result<Cow<'_, str>, Error> {
    if !input.as_bytes().contains(&b'&') {
        return Ok(Cow::Borrowed(input));
    }

    let mut result = String::new();
    let (mut state, mut last_end) = (DecodeState::Normal, 0);
    for (i, &b) in input.as_bytes().iter().enumerate() {
        // use a state machine to find entities
        state = match (state, b) {
            (DecodeState::Normal, b'&') => DecodeState::Entity([0; MAX_ENTITY_LEN], 0),
            (DecodeState::Normal, _) => DecodeState::Normal,
            (DecodeState::Entity(chars, len), b';') => {
                let decoded = match &chars[..len] {
                    [b'a', b'm', b'p'] => '&',
                    [b'a', b'p', b'o', b's'] => '\'',
                    [b'g', b't'] => '>',
                    [b'l', b't'] => '<',
                    [b'q', b'u', b'o', b't'] => '"',
                    [b'#', b'x', hex @ ..] => {
                        // Hexadecimal character reference e.g. "&#x007c;" -> '|'
                        // Unlike XML, `from_str_radix()` accepts a leading `+`
                        str::from_utf8(hex)
                            .ok()
                            .filter(|hex_str| !hex_str.starts_with('+'))
                            .and_then(|hex_str| u32::from_str_radix(hex_str, 16).ok())
                            .and_then(char::from_u32)
                            .filter(valid_xml_character)
                            .ok_or_else(|| {
                                Error::InvalidEntity(
                                    String::from_utf8_lossy(&chars[..len]).into_owned(),
                                )
                            })?
                    }
                    [b'#', decimal @ ..] => {
                        // Decimal character reference e.g. "&#1234;" -> 'Ӓ'
                        str::from_utf8(decimal)
                            .ok()
                            .filter(|decimal_str| !decimal_str.starts_with('+'))
                            .and_then(|decimal_str| u32::from_str(decimal_str).ok())
                            .and_then(char::from_u32)
                            .filter(valid_xml_character)
                            .ok_or_else(|| {
                                Error::InvalidEntity(
                                    String::from_utf8_lossy(&chars[..len]).into_owned(),
                                )
                            })?
                    }
                    _ => {
                        return Err(Error::InvalidEntity(
                            String::from_utf8_lossy(&chars[..len]).into_owned(),
                        ));
                    }
                };

                let start = i - (len + 1); // current position - (length of entity characters + 1 for '&')
                if result.capacity() == 0 {
                    result.reserve(input.len());
                }

                if last_end < start {
                    // Unwrap should be safe: `last_end` and `start` must be at character boundaries.
                    result.push_str(input.get(last_end..start).unwrap());
                }

                last_end = i + 1;
                result.push(decoded);
                DecodeState::Normal
            }
            (DecodeState::Entity(mut chars, len), b) => {
                if len >= MAX_ENTITY_LEN {
                    let mut bytes = Vec::with_capacity(MAX_ENTITY_LEN + 1);
                    bytes.extend(&chars[..len]);
                    bytes.push(b);
                    return Err(Error::InvalidEntity(
                        String::from_utf8_lossy(&bytes).into_owned(),
                    ));
                }

                chars[len] = b;
                DecodeState::Entity(chars, len + 1)
            }
        };
    }

    // Unterminated entity (& without ;) at end of input
    if let DecodeState::Entity(chars, len) = state {
        return Err(Error::InvalidEntity(
            String::from_utf8_lossy(&chars[..len]).into_owned(),
        ));
    }

    Ok(match result.is_empty() {
        true => Cow::Borrowed(input),
        false => {
            // Unwrap should be safe: `last_end` and `input.len()` must be at character boundaries.
            result.push_str(input.get(last_end..input.len()).unwrap());
            Cow::Owned(result)
        }
    })
}

#[derive(Debug)]
enum DecodeState {
    Normal,
    Entity([u8; MAX_ENTITY_LEN], usize),
}

/// Buffer size for the characters of an entity between `&` and `;`.
///
/// Must fit the longest reference we accept: the widest numeric character references are
/// `#x10FFFF` and `#1114111` (the maximum Unicode scalar value), both 8 bytes.
const MAX_ENTITY_LEN: usize = 8;

/// An XML node during deserialization
#[derive(Debug)]
pub enum Node<'xml> {
    /// An attribute name (value follows in a separate AttributeValue node)
    Attribute(Attribute<'xml>),
    /// The value of the preceding Attribute node
    AttributeValue(Cow<'xml, str>),
    /// Closing tag for an element
    Close {
        /// The namespace prefix, if any
        prefix: Option<&'xml str>,
        /// The local name
        local: &'xml str,
    },
    /// Text content
    Text(Cow<'xml, str>),
    /// Opening tag for an element
    Open(Element<'xml>),
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum number of attributes allowed per element
    pub max_attributes: usize,
    /// Maximum number of nested element levels allowed
    pub max_levels: usize,
    /// Maximum number of namespace declarations allowed per element
    pub max_ns_declarations: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_attributes: 64,
            max_levels: 32,
            max_ns_declarations: 32,
        }
    }
}

/// An XML element during deserialization
#[derive(Clone, Copy, Debug)]
pub struct Element<'xml> {
    local: &'xml str,
    default_ns: Option<&'xml str>,
    prefix: Option<&'xml str>,
}

#[derive(Debug)]
struct Level<'xml> {
    /// The qualified name, as expected in the end tag
    name: &'xml str,
    local: &'xml str,
    prefix: Option<&'xml str>,
    default_ns: Option<&'xml str>,
    prefixes: BTreeMap<&'xml str, &'xml str>,
}

/// An XML attribute during deserialization
#[derive(Debug)]
pub struct Attribute<'xml> {
    /// The namespace prefix, if any
    pub prefix: Option<&'xml str>,
    /// The local name
    pub local: &'xml str,
    /// The attribute value
    pub value: Cow<'xml, str>,
}

enum Mut<'a, T> {
    Ref(&'a mut T),
    Owned(T),
}

impl<'a, T> Mut<'a, T> {
    fn borrow<'b>(&'b mut self) -> Mut<'b, T> {
        match self {
            Mut::Ref(r) => Mut::Ref(r),
            Mut::Owned(o) => Mut::Ref(o),
        }
    }
}

impl<T> Deref for Mut<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        match self {
            Mut::Ref(r) => r,
            Mut::Owned(o) => o,
        }
    }
}

impl<T> DerefMut for Mut<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Mut::Ref(r) => r,
            Mut::Owned(o) => o,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnyElement, from_str};

    #[test]
    fn trailing_content() {
        for input in ["<a/>", "<a></a>\n", "<a/><!-- c -->\n"] {
            assert!(from_str::<AnyElement<'_>>(input).is_ok(), "{input:?}");
        }

        for input in [
            "<a/>x",
            "<a/><b/>",
            "<a></a></a>",
            "<a/><",
            "<a/><![CDATA[x]]>",
            "<a/><?xml version='1.0'?>",
        ] {
            assert!(from_str::<AnyElement<'_>>(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn tokenize() {
        let input = "\u{feff}<?xml version='1.0' encoding=\"UTF-8\"?>\n<!-- c -->\
            <a:b xmlns:a='urn:a' c = \"1 &lt; 2\">x<d\n/><![CDATA[<&>]]>]] ></a:b >\n";
        let nodes = Context::new(input)
            .map(|node| node.map(|node| format!("{node:?}")))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        assert_eq!(
            nodes,
            [
                r#"Open(Element { local: "b", default_ns: None, prefix: Some("a") })"#,
                r#"Attribute(Attribute { prefix: None, local: "c", value: "1 < 2" })"#,
                r#"Text("x")"#,
                r#"Open(Element { local: "d", default_ns: None, prefix: None })"#,
                r#"Close { prefix: None, local: "d" }"#,
                r#"Text("<&>")"#,
                r#"Text("]] >")"#,
                r#"Close { prefix: Some("a"), local: "b" }"#,
            ]
        );
    }

    #[test]
    fn tokenize_well_formed() {
        for input in [
            "<a/>",
            "<a></a >",
            "<a\n b = 'c'\td=\"'\"/>",
            "<é:ñ xmlns:é='urn:ü' é:à·='1'/>",
            "<?xml version='1.1' standalone='yes'?><a/><!-- c -->\n",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?><a/>",
        ] {
            assert!(tokenize_all(input).is_ok(), "{input:?}");
        }
    }

    #[test]
    fn tokenize_malformed() {
        for input in [
            "<a>\u{1}</a>",
            "<a b='\u{ffff}'/>",
            "<a b='<'/>",
            "<a>]]></a>",
            "<a b=c/>",
            "<a b/>",
            "<a b='c'd='e'/>",
            "<a b='c",
            "<a",
            "<a>",
            "<a><b></b>",
            "<a>x",
            "<a></b>",
            "<a></ab>",
            "<ab></a>",
            "<a:b xmlns:a='urn:a'></b>",
            "</a>",
            "<a:b:c/>",
            "<:a/>",
            "<1a/>",
            "<a/><b/>",
            "<a/>x",
            "x<a/>",
            "<a><!-- -- --></a>",
            "<a><!-- x</a>",
            "<a><![CDATA[x</a>",
            "<a><?pi?></a>",
            "<!DOCTYPE a><a/>",
            " <?xml version='1.0'?><a/>",
            "<?xml version='2.0'?><a/>",
            "<?xml encoding='UTF-8'?><a/>",
            "<?xml version='1.0' standalone='yes' encoding='UTF-8'?><a/>",
        ] {
            assert!(tokenize_all(input).is_err(), "{input:?}");
        }
    }

    fn tokenize_all(input: &str) -> Result<Vec<Node<'_>>, Error> {
        Context::new(input).collect()
    }

    #[test]
    fn tokenize_after_error() {
        for input in ["<a><b c='\u{f000}", "<a><b c='1' d=", "<a><b c='1' d='<'/>"] {
            let mut context = Context::new(input);
            assert!(context.next().unwrap().is_ok(), "{input:?}");
            assert!(context.next().unwrap().is_err(), "{input:?}");
            let next = context.next().unwrap().unwrap_err();
            assert_eq!(next, Error::UnexpectedEndOfStream, "{input:?}");
        }
    }

    #[test]
    fn test_decode() {
        decode_ok("foo", "foo");
        decode_ok("foo &amp; bar", "foo & bar");
        decode_ok("foo &lt; bar", "foo < bar");
        decode_ok("foo &gt; bar", "foo > bar");
        decode_ok("foo &quot; bar", "foo \" bar");
        decode_ok("foo &apos; bar", "foo ' bar");
        decode_ok("foo &amp;lt; bar", "foo &lt; bar");
        decode_ok("&amp; foo", "& foo");
        decode_ok("foo &amp;", "foo &");
        decode_ok("cbdtéda&amp;sü", "cbdtéda&sü");
        // Decimal character references
        decode_ok("&#1234;", "Ӓ");
        decode_ok("foo &#9; bar", "foo \t bar");
        decode_ok("foo &#124; bar", "foo | bar");
        decode_ok("foo &#1234; bar", "foo Ӓ bar");
        // Hexadecimal character references
        decode_ok("&#xc4;", "Ä");
        decode_ok("&#x00c4;", "Ä");
        decode_ok("foo &#x9; bar", "foo \t bar");
        decode_ok("foo &#x007c; bar", "foo | bar");
        decode_ok("foo &#xc4; bar", "foo Ä bar");
        decode_ok("foo &#x00c4; bar", "foo Ä bar");
        decode_ok("foo &#x10de; bar", "foo პ bar");
        // Widest numeric references: the maximum Unicode scalar value
        decode_ok("&#x10FFFF;", "\u{10FFFF}");
        decode_ok("&#1114111;", "\u{10FFFF}");

        decode_err("&");
        decode_err("&#");
        decode_err("&#;");
        decode_err("&#+65;");
        decode_err("&#x+41;");
        decode_err("&#X41;");
        decode_err("&#-65;");
        decode_err("foo&");
        decode_err("&bar");
        decode_err("&foo;");
        decode_err("&foobar;");
        decode_err("cbdtéd&ampü");
    }

    fn decode_ok(input: &str, expected: &'static str) {
        assert_eq!(decode(input).unwrap(), expected, "{input:?}");
    }

    fn decode_err(input: &str) {
        assert!(decode(input).is_err(), "{input:?}");
    }
}
