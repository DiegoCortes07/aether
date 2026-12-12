//! Responses web search is separate from Chat Completions and the MCP native runner.
use super::*;
use crate::web_research::{direct::{self, Wire}, NativeSearch};

pub(super) fn capability(provider: &OpenAiApiProvider) -> NativeSearch {
    let snapshot = provider.clone();
    NativeSearch::new("OpenAI API", Wire::OpenAi.endpoint(), move |query, stop| {
        direct::search(Wire::OpenAi, &snapshot.model, query, stop, || snapshot.key())
    })
}
