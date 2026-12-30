use std::borrow::Cow;
use std::fmt::Write;

use bencher::Bencher;
use bencher::{benchmark_group, benchmark_main};
use instant_xml::{FromXml, from_str};

fn decode_short_ascii(bench: &mut Bencher) {
    let xml = "<Element><inner>foobar</inner></Element>";
    bench.iter(|| {
        from_str::<Element<'_>>(xml).unwrap();
    })
}

fn decode_longer_ascii(bench: &mut Bencher) {
    let mut xml = String::with_capacity(4096);
    xml.push_str("<Element><inner>");
    for _ in 0..64 {
        xml.push_str("abcdefghijklmnopqrstuvwxyz");
        xml.push_str("ABCDEFGHIJKLMNOPQRSTUVWXYZ");
        xml.push_str("0123456789");
    }
    xml.push_str("</inner></Element>");

    bench.iter(|| {
        from_str::<Element<'_>>(&xml).unwrap();
    })
}

fn decode_short_escaped(bench: &mut Bencher) {
    let xml = "<Element><inner>foo &amp; bar</inner></Element>";
    bench.iter(|| {
        from_str::<Element<'_>>(xml).unwrap();
    })
}

fn decode_longer_escaped(bench: &mut Bencher) {
    let mut xml = String::with_capacity(4096);
    xml.push_str("<Element><inner>");
    for _ in 0..64 {
        xml.push_str("abcdefghijklmnopqrstuvwxyz");
        xml.push_str("ABCDEFGHIJKLMNOPQRSTUVWXYZ");
        xml.push_str("0123456789");
        xml.push_str("&quot;");
    }
    xml.push_str("</inner></Element>");

    bench.iter(|| {
        from_str::<Element<'_>>(&xml).unwrap();
    })
}

#[derive(Debug, FromXml)]
struct Element<'a> {
    #[allow(dead_code)]
    inner: Cow<'a, str>,
}

fn decode_attributes(bench: &mut Bencher) {
    let mut xml = String::with_capacity(64 * 1024);
    xml.push_str("<Vertices>");
    for i in 0..1024 {
        let (x, y, z) = (i as f64 * 0.1, i as f64 * -0.2, i as f64 * 0.3);
        write!(xml, r#"<Vertex x="{x:.4}" y="{y:.4}" z="{z:.4}"></Vertex>"#).unwrap();
    }
    xml.push_str("</Vertices>");

    bench.bytes = xml.len() as u64;
    bench.iter(|| {
        from_str::<Vertices>(&xml).unwrap();
    })
}

#[derive(Debug, FromXml)]
struct Vertices {
    #[allow(dead_code)]
    vertices: Vec<Vertex>,
}

#[derive(Debug, FromXml)]
struct Vertex {
    #[allow(dead_code)]
    #[xml(attribute)]
    x: f64,
    #[allow(dead_code)]
    #[xml(attribute)]
    y: f64,
    #[allow(dead_code)]
    #[xml(attribute)]
    z: f64,
}

benchmark_group!(
    benches,
    decode_short_ascii,
    decode_longer_ascii,
    decode_short_escaped,
    decode_longer_escaped,
    decode_attributes,
);
benchmark_main!(benches);
