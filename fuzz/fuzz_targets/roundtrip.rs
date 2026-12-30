#![no_main]

use std::borrow::Cow;

use instant_xml::{FromXml, ToXml, from_str, to_string};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &str| {
    let Ok(doc) = from_str::<Doc<'_>>(input) else {
        return;
    };

    let xml = to_string(&doc).unwrap();
    assert_eq!(from_str::<Doc<'_>>(&xml).as_ref(), Ok(&doc), "{xml}");
});

#[derive(Debug, FromXml, PartialEq, ToXml)]
#[xml(ns(NS, x = EXT))]
struct Doc<'a> {
    #[xml(attribute)]
    id: u32,
    #[xml(attribute, ns(EXT))]
    style: Option<Style>,
    #[xml(borrow)]
    title: Cow<'a, str>,
    note: Option<String>,
    #[xml(ns(EXT))]
    flag: Option<bool>,
    #[xml(borrow)]
    entries: Vec<Entry<'a>>,
}

#[derive(Debug, FromXml, PartialEq, ToXml)]
#[xml(forward)]
enum Entry<'a> {
    #[xml(borrow)]
    Item(Item<'a>),
    #[xml(borrow)]
    Group(Group<'a>),
}

#[derive(Debug, FromXml, PartialEq, ToXml)]
#[xml(ns(NS))]
struct Item<'a> {
    #[xml(attribute, borrow)]
    name: Cow<'a, str>,
    #[xml(direct)]
    value: Option<i64>,
}

#[derive(Debug, FromXml, PartialEq, ToXml)]
#[xml(ns(NS))]
struct Group<'a> {
    style: Style,
    #[xml(borrow)]
    entries: Vec<Entry<'a>>,
}

#[derive(Clone, Copy, Debug, FromXml, PartialEq, ToXml)]
#[xml(scalar, rename_all = "lowercase")]
enum Style {
    Plain,
    Fancy,
}

const NS: &str = "urn:fuzz";
const EXT: &str = "urn:fuzz:ext";
