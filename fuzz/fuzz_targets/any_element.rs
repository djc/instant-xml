#![no_main]

use instant_xml::{AnyElement, from_str};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &str| {
    let _ = from_str::<AnyElement<'_>>(input);
});
