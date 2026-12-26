//! Oxigraph's parser and serializer, as the independent check of the codecs.

use std::path::{Path, PathBuf};

use oxigraph::io::{RdfFormat, RdfParser};
use oxrdf::{GraphName, Quad};
use turbo_rdf_io::{DocumentParser, ParseError, RdfSyntax};

/// The statements and prefixes of a document, or why it was refused.
pub type Document = Result<(Vec<Quad>, Vec<(String, String)>), String>;

pub fn format(syntax: RdfSyntax) -> RdfFormat {
    match syntax {
        RdfSyntax::Turtle => RdfFormat::Turtle,
        RdfSyntax::NTriples => RdfFormat::NTriples,
        RdfSyntax::NQuads => RdfFormat::NQuads,
        RdfSyntax::TriG => RdfFormat::TriG,
        RdfSyntax::RdfXml => RdfFormat::RdfXml,
        RdfSyntax::N3 => RdfFormat::N3,
        RdfSyntax::JsonLd => RdfFormat::JsonLd {
            profile: Default::default(),
        },
    }
}

/// `text` read by Oxigraph, with blank node labels kept.
pub fn read(syntax: RdfSyntax, text: &str, base: Option<&str>, graph: GraphName) -> Document {
    let mut parser = RdfParser::from_format(format(syntax)).with_default_graph(graph);
    if let Some(base) = base {
        parser = parser.with_base_iri(base).map_err(|e| e.to_string())?;
    }
    let mut reader = parser.for_slice(text);
    let mut quads = Vec::new();
    for quad in reader.by_ref() {
        quads.push(quad.map_err(|e| e.to_string())?);
    }
    let prefixes = reader.prefixes().map(|(p, n)| (p.into(), n.into()));
    Ok((quads, sorted(prefixes.collect())))
}

/// `text` read by this package, with blank node labels kept.
pub fn ours(syntax: RdfSyntax, text: &str, base: Option<&str>, graph: GraphName) -> Document {
    let mut quads = Vec::new();
    let prefixes = DocumentParser::new(syntax)
        .with_base_iri(base)
        .with_default_graph(graph)
        .parse(text, |quad| {
            quads.push(quad.into_owned());
            Ok::<_, ParseError>(())
        })
        .map_err(|error| error.to_string())?;
    Ok((quads, sorted(prefixes.prefixes)))
}

/// Oxigraph lists prefixes in no fixed order.
fn sorted(mut prefixes: Vec<(String, String)>) -> Vec<(String, String)> {
    prefixes.sort();
    prefixes
}

/// The vendored W3C files with one of `extensions`.
#[allow(dead_code)]
pub fn w3c_files(extensions: &[&str]) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/w3c-rdf-tests");
    let mut pending = vec![root];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .is_some_and(|found| extensions.iter().any(|extension| found == *extension))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    assert!(!files.is_empty(), "no files with extension {extensions:?}");
    files
}
