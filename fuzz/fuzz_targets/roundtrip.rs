#![no_main]

use std::{borrow::Cow, net::IpAddr};

use instant_xml::{FromXml, ToXml, from_str, to_string};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &str| {
    let Ok(doc) = from_str::<Doc<'_>>(input) else {
        return;
    };

    let xml = to_string(&doc).unwrap();
    let again = match from_str::<Doc<'_>>(&xml) {
        Ok(again) => again,
        Err(error) => panic!("{error}: {xml}"),
    };

    // Compare the `Debug` output so that NaN is equal to itself
    assert_eq!(format!("{again:?}"), format!("{doc:?}"), "{xml}");
});

#[derive(Debug, FromXml, ToXml)]
#[xml(rename_all = "kebab-case", ns(NS, x = EXT, o = OTHER))]
struct Doc<'a> {
    #[xml(attribute)]
    id: u32,
    #[xml(attribute, ns(EXT))]
    style: Option<Style>,
    #[xml(attribute, borrow)]
    label: Option<Cow<'a, str>>,
    #[xml(attribute)]
    initial: Option<char>,
    #[xml(attribute)]
    on: Option<bool>,
    #[xml(borrow)]
    title: Cow<'a, str>,
    note: Option<String>,
    #[xml(borrow)]
    alias: Option<Cow<'a, str>>,
    #[xml(borrow)]
    tag: Vec<Cow<'a, str>>,
    owned_tag: Vec<String>,
    #[xml(ns(EXT))]
    flag: Option<bool>,
    ratio: Option<f64>,
    addr: Option<IpAddr>,
    #[xml(rename = "sz")]
    size: Option<u8>,
    level: Option<Level>,
    pair: Option<Pair>,
    marker: Option<Marker>,
    number: Option<Number>,
    boxed: Option<Box<Leaf>>,
    #[xml(borrow)]
    inline: Option<Inline<'a>>,
    foreign: Option<Foreign>,
    forced: Option<Forced>,
    #[xml(borrow)]
    entries: Vec<Entry<'a>>,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct Pair(String, Marker);

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct Marker;

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct Number(i16);

#[derive(Debug, FromXml, ToXml)]
#[xml(rename = "leaf", ns(NS))]
struct Leaf {
    v: f32,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(transparent)]
struct Inline<'a> {
    first: First,
    #[xml(borrow)]
    second: Second<'a>,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct First {
    i: u8,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct Second<'a> {
    #[xml(borrow)]
    s: Cow<'a, str>,
}

/// A child with a different default namespace than its parent
#[derive(Debug, FromXml, ToXml)]
#[xml(ns(OTHER, x = EXT))]
struct Foreign {
    #[xml(attribute)]
    plain: Option<String>,
    #[xml(attribute, ns(EXT))]
    qualified: Option<String>,
    inner: Option<String>,
    #[xml(ns(EXT))]
    ext: Option<u16>,
    #[xml(ns(NS))]
    back: Vec<Level>,
    nested: Option<Box<Self>>,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(EXT), force_prefix)]
struct Forced {
    #[xml(attribute)]
    a: Option<String>,
    child: Option<String>,
    again: Option<Box<Self>>,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(forward)]
enum Entry<'a> {
    #[xml(borrow)]
    Item(Item<'a>),
    #[xml(borrow)]
    Group(Group<'a>),
    Text(Text),
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct Item<'a> {
    #[xml(attribute, borrow)]
    name: Cow<'a, str>,
    #[xml(direct)]
    value: Option<i64>,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS))]
struct Group<'a> {
    style: Style,
    #[xml(borrow)]
    entries: Vec<Entry<'a>>,
}

#[derive(Debug, FromXml, ToXml)]
#[xml(ns(NS, o = OTHER))]
struct Text {
    #[xml(attribute, ns(OTHER))]
    lang: Option<String>,
    #[xml(direct)]
    content: String,
}

#[derive(Clone, Copy, Debug, FromXml, ToXml)]
#[xml(scalar, rename_all = "lowercase")]
enum Style {
    Plain,
    Fancy,
}

#[derive(Clone, Copy, Debug, FromXml, ToXml)]
#[xml(scalar)]
enum Level {
    Low = 1,
    #[xml(rename = "mid")]
    Mid,
    High = 3,
}

const NS: &str = "urn:fuzz";
const EXT: &str = "urn:fuzz:ext";
const OTHER: &str = "urn:fuzz:other";
