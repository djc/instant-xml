use similar_asserts::assert_eq;

use instant_xml::{FromXml, ToXml, from_str, to_string};

#[test]
fn shadowed_names() {
    let v = Kind {
        error: Error::Fatal,
        id: Id(Accumulate { value: 1 }),
        node: Node::Accumulate(Accumulate { value: 2 }),
    };

    let xml = r#"<Kind error="Fatal"><Id><Accumulate><value>1</value></Accumulate></Id><Accumulate><value>2</value></Accumulate></Kind>"#;
    assert_eq!(xml, to_string(&v).unwrap());
    assert_eq!(v, from_str(xml).unwrap());
}

// These types share their names with the items that the generated code uses

#[derive(Debug, Eq, FromXml, PartialEq, ToXml)]
struct Kind {
    #[xml(attribute)]
    error: Error,
    id: Id,
    node: Node,
}

#[derive(Debug, Eq, FromXml, PartialEq, ToXml)]
#[xml(scalar)]
enum Error {
    Fatal,
    Benign,
}

#[derive(Debug, Eq, FromXml, PartialEq, ToXml)]
struct Id(Accumulate);

#[derive(Debug, Eq, FromXml, PartialEq, ToXml)]
#[xml(forward)]
enum Node {
    Accumulate(Accumulate),
}

#[derive(Debug, Eq, FromXml, PartialEq, ToXml)]
struct Accumulate {
    value: u8,
}

#[test]
fn unimported_traits() {
    let v = unimported::Outer {
        attr: unimported::Scalar::A,
        inline: unimported::Inline {
            tuple: unimported::Tuple(1),
        },
        forward: unimported::Forward::Unit(unimported::Unit),
    };

    let xml = r#"<Outer attr="A"><Tuple>1</Tuple><Unit /></Outer>"#;
    assert_eq!(xml, to_string(&v).unwrap());
    assert_eq!(v, from_str(xml).unwrap());
}

mod unimported {
    #[derive(Debug, Eq, PartialEq, instant_xml::FromXml, instant_xml::ToXml)]
    pub(super) struct Outer {
        #[xml(attribute)]
        pub(super) attr: Scalar,
        pub(super) inline: Inline,
        pub(super) forward: Forward,
    }

    #[derive(Debug, Eq, PartialEq, instant_xml::FromXml, instant_xml::ToXml)]
    #[xml(scalar)]
    pub(super) enum Scalar {
        A,
        B,
    }

    #[derive(Debug, Eq, PartialEq, instant_xml::FromXml, instant_xml::ToXml)]
    #[xml(transparent)]
    pub(super) struct Inline {
        pub(super) tuple: Tuple,
    }

    #[derive(Debug, Eq, PartialEq, instant_xml::FromXml, instant_xml::ToXml)]
    pub(super) struct Tuple(pub(super) u8);

    #[derive(Debug, Eq, PartialEq, instant_xml::FromXml, instant_xml::ToXml)]
    #[xml(forward)]
    pub(super) enum Forward {
        Unit(Unit),
    }

    #[derive(Debug, Eq, PartialEq, instant_xml::FromXml, instant_xml::ToXml)]
    pub(super) struct Unit;
}
