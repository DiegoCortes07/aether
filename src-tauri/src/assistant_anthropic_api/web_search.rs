//! Server-side web search is separate from ordinary Messages and the MCP native runner.
use super::*;
use crate::web_research::{direct::{self, Wire}, NativeSearch};

pub(super) fn capability(provider: &AnthropicApiProvider) -> NativeSearch {
    let snapshot = provider.clone();
    NativeSearch::new("Anthropic API", Wire::Anthropic.endpoint(), move |query, stop| {
        direct::search(Wire::Anthropic, &snapshot.model, query, stop, || snapshot.stored_key())
    })
}
