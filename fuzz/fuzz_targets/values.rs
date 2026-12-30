#![no_main]

use instant_xml::{Deserializer, de::Limits, to_string};
use instant_xml_fuzz::Doc;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|doc: Doc<'_>| {
    // Strings may contain characters that are not allowed in XML
    let Ok(xml) = to_string(&doc) else {
        return;
    };

    // Recursive types can be nested more deeply than the default limit allows
    let mut limits = Limits::default();
    limits.max_levels = usize::MAX;
    let again = Deserializer::new(&xml)
        .and_then(|deserializer| deserializer.with_limits(limits).deserialize::<Doc<'_>>());
    let again = match again {
        Ok(again) => again,
        Err(error) => panic!("{error}: {xml}"),
    };

    // Compare the `Debug` output so that NaN is equal to itself
    assert_eq!(format!("{again:?}"), format!("{doc:?}"), "{xml}");
});
