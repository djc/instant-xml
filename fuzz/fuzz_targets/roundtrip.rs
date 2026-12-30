#![no_main]

use instant_xml::{from_str, to_string};
use instant_xml_fuzz::Doc;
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
