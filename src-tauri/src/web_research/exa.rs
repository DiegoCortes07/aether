//! One anonymous search at a fixed endpoint. No tool discovery, user server, URL fetch,
//! credentials, or model-selected arguments. The advanced tool returns JSON, not a list
//! of links interpolated into prose: https://github.com/exa-labs/exa-mcp-server.
use super::*;
use serde_json::{json, Value};

pub(crate) const ENDPOINT: &str = "https://mcp.exa.ai/mcp?tools=web_search_advanced_exa";

pub(super) fn request(query: &str) -> SearchResult<Value> {
    let query = checked_topic(query)?;
    Ok(json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "web_search_advanced_exa", "arguments": {
            "query": query, "numResults": MAX_RESULTS, "textMaxCharacters": MAX_PASSAGE_CHARS,
            "enableHighlights": true, "highlightsMaxCharacters": MAX_MATCH_CHARS
        }}
    }))
}

pub(crate) fn search(query: &str, stop: &AtomicBool) -> Result<String, String> {
    let body = request(query).map_err(|e| e.to_string())?.to_string();
    let client = search_agent();
    if !active(stop) { return Err("cancelled".into()); }
    let response = client.post(ENDPOINT)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/event-stream")
        .send_string(&body).map_err(|e| refused(&e).to_string())?;
    if response.status() != 200 { return Err(SearchError::Provider.to_string()); }
    let bytes = read_bounded(response.into_reader()).map_err(|e| e.to_string())?;
    if !active(stop) { return Err("cancelled".into()); }
    let text = std::str::from_utf8(&bytes).map_err(|_| SearchError::Response.to_string())?;
    decode(text, &retrieval_date().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub(super) fn decode(body: &str, today: &str) -> SearchResult<String> {
    // Streamable HTTP can frame the single reply as SSE or return JSON directly.
    // Do not accept a second result, a different RPC id, error text or prose as evidence.
    let mut data = body.lines().filter_map(|line| line.strip_prefix("data:"));
    let frame = data.next().unwrap_or(body);
    let rpc: Value = serde_json::from_str(frame).map_err(|_| SearchError::Response)?;
    let result = &rpc["result"];
    // The free allowance ran out. It arrives as an ordinary tool error with this mark.
    if rpc["id"] == 1 && result["isError"] == true && result["_meta"]["ai.exa/rateLimited"] == true { return Err(SearchError::RateLimited); }
    if data.next().is_some() || rpc["jsonrpc"] != "2.0" || rpc["id"] != 1 || rpc.get("error").is_some()
        || !matches!(&result["isError"], Value::Null | Value::Bool(false)) {
        return Err(SearchError::Response);
    }
    let content = result["content"].as_array().ok_or(SearchError::Response)?;
    if content.len() != 1 || content[0]["type"] != "text" { return Err(SearchError::Response); }
    let payload = content[0]["text"].as_str().ok_or(SearchError::Response)?;
    let search: SearchResponse = serde_json::from_str(payload).map_err(|_| SearchError::Response)?;
    let sources = search.results.into_iter().filter_map(|row| Some(Source {
        title: row["title"].as_str()?.to_owned(),
        url: row["url"].as_str()?.to_owned(),
        content: matches(&row),
        raw_content: row["text"].as_str().map(str::to_owned),
        published_date: row["publishedDate"].as_str().map(str::to_owned),
    }));
    // No API key to redact; use the same non-matching sentinel as native_evidence.
    evidence_from(sources, "\0", today)
}

// The start of the page can be nothing but navigation: `deepened` puts these matched
// passages of the same result first, with their boundaries visible.
fn matches(row: &Value) -> String {
    row["highlights"].as_array().into_iter().flatten()
        .filter_map(Value::as_str)
        .map(|text| source_text(text, MAX_MATCH_CHARS))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>().join(" … ")
}
