//! XML deserialization support code

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::mem;
use std::ops::{Deref, DerefMut};
use std::str::{self, FromStr};

use xmlparser::{ElementEnd, Token, Tokenizer};

use crate::impls::{CowStrAccumulator, OptionAccumulator};
use crate::{Accumulate, Error, FromXml, Id};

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
        value.try_done("<root element>")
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

    /// Hand the rest of the current element's content to the caller as raw tokens.
    ///
    /// - Any attributes of the current element that have not been read yet are
    ///   skipped. Read them with [`Iterator::next`] first if you need them.
    /// - Tokens are yielded until the current element's matching close tag, which
    ///   is consumed; afterwards this deserializer is done, and the namespace
    ///   stack is exactly as if the element had been read node by node.
    /// - Namespace declarations found inside the raw section are not tracked: [`Deserializer::namespace`] still
    ///   resolves prefixes declared on the current element or its ancestors.
    /// - Attribute values and text have XML entities decoded, as everywhere else.
    pub fn raw_children(&mut self) -> RawChildren<'_, 'xml> {
        let mut finished = self.done;
        // Drop pending attribute records of the current element. A pending
        // `Close` means it was an empty element (`<vertices/>`): consume it.
        while let Some(record) = self.context.records.pop_front() {
            if let Node::Close { .. } = record {
                self.context.stack.pop();
                finished = true;
            }
        }
        self.done = true;
        self.node = None;
        RawChildren {
            context: &mut self.context,
            parent: self.parent,
            depth: 0,
            finished,
        }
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
    parser: Tokenizer<'xml>,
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
            parser: Tokenizer::from(input),
            stack: Vec::new(),
            attributes: Vec::new(),
            next: 0,
            empty: false,
            limits: Limits::default(),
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

        loop {
            match self.parser.next()? {
                Ok(Token::ElementStart { prefix, local, .. }) => {
                    if self.stack.len() >= self.limits.max_levels {
                        return Some(Err(Error::Other(
                            "maximum number of nested element levels exceeded".to_owned(),
                        )));
                    }

                    self.attributes.clear();
                    self.next = 0;
                    let prefix = prefix.as_str();
                    self.stack.push(Level {
                        local: local.as_str(),
                        prefix: match prefix.is_empty() {
                            true => None,
                            false => Some(prefix),
                        },
                        default_ns: None,
                        prefixes: BTreeMap::new(),
                    });
                }
                Ok(Token::ElementEnd { end, .. }) => match end {
                    ElementEnd::Open => {
                        let Some(level) = self.stack.last() else {
                            return Some(Err(Error::UnexpectedState(
                                "opening element with no parent",
                            )));
                        };

                        let element = Element {
                            local: level.local,
                            prefix: level.prefix,
                            default_ns: level.default_ns,
                        };

                        return Some(Ok(Node::Open(element)));
                    }
                    ElementEnd::Close(prefix, v) => {
                        let Some(level) = self.stack.pop() else {
                            return Some(Err(Error::UnexpectedState(
                                "closing element without parent",
                            )));
                        };

                        let prefix = match prefix.is_empty() {
                            true => None,
                            false => Some(prefix.as_str()),
                        };

                        return Some(match v.as_str() == level.local && prefix == level.prefix {
                            true => Ok(Node::Close {
                                prefix,
                                local: level.local,
                            }),
                            false => Err(Error::UnexpectedState("close element mismatch")),
                        });
                    }
                    ElementEnd::Empty => {
                        let Some(level) = self.stack.last() else {
                            return Some(Err(Error::UnexpectedState(
                                "opening element with no parent",
                            )));
                        };

                        self.empty = true;
                        let element = Element {
                            local: level.local,
                            prefix: level.prefix,
                            default_ns: level.default_ns,
                        };

                        return Some(Ok(Node::Open(element)));
                    }
                },
                Ok(Token::Attribute {
                    prefix,
                    local,
                    value,
                    ..
                }) => {
                    if prefix.is_empty() && local.as_str() == "xmlns" {
                        match self.stack.last_mut() {
                            Some(level) => level.default_ns = Some(value.as_str()),
                            None => {
                                return Some(Err(Error::UnexpectedState(
                                    "attribute without element context",
                                )));
                            }
                        }
                    } else if prefix.as_str() == "xmlns" {
                        match self.stack.last_mut() {
                            Some(level) => {
                                if level.prefixes.len() >= self.limits.max_ns_declarations {
                                    return Some(Err(Error::Other(
                                        "maximum number of namespace declarations exceeded"
                                            .to_owned(),
                                    )));
                                }

                                level.prefixes.insert(local.as_str(), value.as_str());
                            }
                            None => {
                                return Some(Err(Error::UnexpectedState(
                                    "attribute without element context",
                                )));
                            }
                        }
                    } else {
                        if self.attributes.len() >= self.limits.max_attributes {
                            return Some(Err(Error::Other(
                                "maximum number of attributes exceeded".to_owned(),
                            )));
                        }

                        let value = match decode(value.as_str()) {
                            Ok(value) => value,
                            Err(e) => return Some(Err(e)),
                        };

                        self.attributes.push(Attribute {
                            prefix: match prefix.is_empty() {
                                true => None,
                                false => Some(prefix.as_str()),
                            },
                            local: local.as_str(),
                            value,
                        });
                    }
                }
                Ok(Token::Text { text }) => {
                    return Some(decode(text.as_str()).map(Node::Text));
                }
                Ok(Token::Cdata { text, .. }) => {
                    return Some(Ok(Node::Text(Cow::Borrowed(text.as_str()))));
                }
                Ok(token @ Token::Declaration { .. }) => {
                    if !self.stack.is_empty() {
                        return Some(Err(Error::UnexpectedToken(format!("{token:?}"))));
                    }
                }
                Ok(Token::Comment { .. }) => continue,
                Ok(token) => return Some(Err(Error::UnexpectedToken(format!("{token:?}")))),
                Err(e) => return Some(Err(Error::Parse(e))),
            }
        }
    }
}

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

    match deserializer.take_str()? {
        Some(value) => into.inner = Some(value),
        None => return Ok(()),
    };

    deserializer.ignore()?;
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

/// Deserialize a borrowed `Cow<[u8]>` value
///
/// Helper function for deserializing `Cow<[u8]>` with zero-copy borrowing from the input.
pub fn borrow_cow_slice_u8<'xml>(
    into: &mut Option<Cow<'xml, [u8]>>,
    field: &'static str,
    deserializer: &mut Deserializer<'_, 'xml>,
) -> Result<(), Error> {
    if into.is_some() {
        return Err(Error::DuplicateValue(field));
    }

    if let Some(value) = deserializer.take_str()? {
        *into = Some(match value {
            Cow::Borrowed(v) => Cow::Borrowed(v.as_bytes()),
            Cow::Owned(v) => Cow::Owned(v.into_bytes()),
        });
    }

    deserializer.ignore()?;
    Ok(())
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
                    [b'#', b'x' | b'X', hex @ ..] => {
                        // Hexadecimal character reference e.g. "&#x007c;" -> '|'
                        str::from_utf8(hex)
                            .ok()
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

/// Valid character ranges per <https://www.w3.org/TR/xml/#NT-Char>
fn valid_xml_character(c: &char) -> bool {
    matches!(c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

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

/// A raw token from [`Deserializer::raw_children`].
#[derive(Debug)]
pub enum RawToken<'xml> {
    /// `<prefix:local` — start of an element's start tag
    ElementStart {
        /// Namespace prefix as written (empty if none)
        prefix: &'xml str,
        /// Local name
        local: &'xml str,
    },
    /// An attribute of the element whose start tag is open
    Attribute {
        /// Namespace prefix as written (empty if none)
        prefix: &'xml str,
        /// Local name
        local: &'xml str,
        /// Value with entities decoded
        value: Cow<'xml, str>,
    },
    /// `>` — end of a start tag; children follow
    StartTagEnd,
    /// `/>` — end of an empty element
    EmptyElementEnd,
    /// `</prefix:local>` — close tag of a child element
    Close {
        /// Namespace prefix as written (empty if none)
        prefix: &'xml str,
        /// Local name
        local: &'xml str,
    },
    /// Text or CDATA content (entities decoded for text)
    Text(Cow<'xml, str>),
}

/// Iterator returned by [`Deserializer::raw_children`].
pub struct RawChildren<'a, 'xml> {
    context: &'a mut Context<'xml>,
    parent: Element<'xml>,
    depth: usize,
    finished: bool,
}

impl<'xml> Iterator for RawChildren<'_, 'xml> {
    type Item = Result<RawToken<'xml>, Error>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        loop {
            let token = match self.context.parser.next() {
                Some(Ok(t)) => t,
                Some(Err(e)) => {
                    self.finished = true;
                    return Some(Err(Error::Parse(e)));
                }
                None => {
                    self.finished = true;
                    return Some(Err(Error::UnexpectedEndOfStream));
                }
            };
            return Some(Ok(match token {
                Token::ElementStart { prefix, local, .. } => {
                    self.depth += 1;
                    if self.context.stack.len() + self.depth > self.context.limits.max_levels {
                        self.finished = true;
                        return Some(Err(Error::Other(
                            "maximum number of nested element levels exceeded".to_owned(),
                        )));
                    }
                    RawToken::ElementStart {
                        prefix: prefix.as_str(),
                        local: local.as_str(),
                    }
                }
                Token::Attribute {
                    prefix,
                    local,
                    value,
                    ..
                } => {
                    let raw = value.as_str();
                    let value = if raw.as_bytes().contains(&b'&') {
                        match decode(raw) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        }
                    } else {
                        Cow::Borrowed(raw)
                    };
                    RawToken::Attribute {
                        prefix: prefix.as_str(),
                        local: local.as_str(),
                        value,
                    }
                }
                Token::ElementEnd {
                    end: ElementEnd::Open,
                    ..
                } => RawToken::StartTagEnd,
                Token::ElementEnd {
                    end: ElementEnd::Empty,
                    ..
                } => {
                    self.depth -= 1;
                    RawToken::EmptyElementEnd
                }
                Token::ElementEnd {
                    end: ElementEnd::Close(prefix, local),
                    ..
                } => {
                    if self.depth == 0 {
                        // Close tag of the element raw_children() was called on.
                        self.finished = true;
                        let prefix = match prefix.is_empty() {
                            true => None,
                            false => Some(prefix.as_str()),
                        };
                        if local.as_str() != self.parent.local || prefix != self.parent.prefix {
                            return Some(Err(Error::UnexpectedState("close element mismatch")));
                        }
                        self.context.stack.pop();
                        return None;
                    }
                    self.depth -= 1;
                    RawToken::Close {
                        prefix: prefix.as_str(),
                        local: local.as_str(),
                    }
                }
                Token::Text { text } => match decode(text.as_str()) {
                    Ok(t) => RawToken::Text(t),
                    Err(e) => return Some(Err(e)),
                },
                Token::Cdata { text, .. } => RawToken::Text(Cow::Borrowed(text.as_str())),
                Token::Comment { .. } => continue,
                other => {
                    self.finished = true;
                    return Some(Err(Error::UnexpectedToken(format!("{other:?}"))));
                }
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
