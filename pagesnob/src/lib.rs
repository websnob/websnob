mod config;
mod parser;
pub mod types;

pub use config::{Encoding, encoding, set_encoding};
pub use types::*;

/// Parse an HTML string and extract forms, buttons, links, inputs, and plain text.
pub fn parse(html: &str) -> Html {
    let mut result = parser::Parser::new(html.as_bytes()).parse();
    result.source = html.to_owned();
    result
}
