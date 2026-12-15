//! Provider-specific content blocks for ephemeral MCP tool images.
//! This module never persists image bytes or turns them into diagnostics.

use crate::aether::mcp_rpc::{ToolImage, ToolResult};
use serde_json::{json, Value};

pub(super) fn anthropic_blocks(result: &ToolResult) -> Vec<Value> {
    let mut blocks = vec![json!({"type":"text", "text":result.text})];
    blocks.extend(result.images.iter().map(|image| {
        json!({
            "type":"image",
            "source":{"type":"base64", "media_type":"image/png", "data":image.base64()}
        })
    }));
    blocks
}

pub(super) fn deepseek_blocks(result: &ToolResult) -> Vec<Value> {
    let mut blocks = vec![json!({"type":"text", "text":result.text})];
    blocks.extend(result.images.iter().map(|image: &ToolImage| {
        json!({
            "type":"image_url",
            "image_url":{"url":format!("data:image/png;base64,{}", image.base64())}
        })
    }));
    blocks
}
