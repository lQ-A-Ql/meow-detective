use std::sync::LazyLock;

use serde_json::Value;

static READ_REQUEST: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/mcp/v1/files.ReadFileRequest.schema.json"
    ))
});
static READ_RESPONSE: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/mcp/v1/files.FileChunk.schema.json"
    ))
});
static CLOSE_REQUEST: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/mcp/v1/files.CloseFileRequest.schema.json"
    ))
});
static CLOSE_RESPONSE: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/mcp/v1/files.CloseFileResponse.schema.json"
    ))
});
static LIST_RESPONSE: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/evidence/v1/catalog.FileRowsPage.schema.json"
    ))
});
static METADATA_REQUEST: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/evidence/v1/catalog.GetFileMetadataRequest.schema.json"
    ))
});
static METADATA_RESPONSE: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/evidence/v1/catalog.FileEntryRow.schema.json"
    ))
});
static EXTRACT_REQUEST: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/mcp/v1/files.ExtractEvidenceFileRequest.schema.json"
    ))
});
static EXTRACT_RESPONSE: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/evidence/v1/catalog.FileExtractionResult.schema.json"
    ))
});
static ANALYZE_IMAGE_STEG_REQUEST: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/mcp/v1/files.AnalyzeImageStegRequest.schema.json"
    ))
});
static ANALYZE_IMAGE_STEG_RESPONSE: LazyLock<Value> = LazyLock::new(|| {
    schema(include_str!(
        "../schema/meow/preview/steg/v1/steg.ImageSteg.schema.json"
    ))
});

pub(crate) fn schema(json: &str) -> Value {
    let document: Value = serde_json::from_str(json).expect("generated MCP Schema is valid JSON");
    let name = document["$ref"]
        .as_str()
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .expect("generated MCP Schema has an internal root reference");
    let mut root = document["$defs"][name].clone();
    root["$defs"] = document["$defs"].clone();
    root["$schema"] = document["$schema"].clone();
    root
}

pub(crate) fn active_case_schema(mut schema: Value) -> Value {
    schema["properties"]
        .as_object_mut()
        .expect("generated MCP Schema properties are an object")
        .remove("caseId");
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|field| field.as_str() != Some("caseId"));
    }
    schema
}

pub fn read_request_schema() -> Value {
    READ_REQUEST.clone()
}

pub fn read_response_schema() -> Value {
    READ_RESPONSE.clone()
}

pub fn close_request_schema() -> Value {
    CLOSE_REQUEST.clone()
}

pub fn close_response_schema() -> Value {
    CLOSE_RESPONSE.clone()
}

pub fn list_response_schema() -> Value {
    LIST_RESPONSE.clone()
}

pub fn metadata_request_schema() -> Value {
    METADATA_REQUEST.clone()
}

pub fn metadata_response_schema() -> Value {
    METADATA_RESPONSE.clone()
}

pub fn extraction_request_schema() -> Value {
    EXTRACT_REQUEST.clone()
}

pub fn extraction_response_schema() -> Value {
    EXTRACT_RESPONSE.clone()
}

pub fn analyze_image_steg_request_schema() -> Value {
    ANALYZE_IMAGE_STEG_REQUEST.clone()
}

pub fn analyze_image_steg_response_schema() -> Value {
    ANALYZE_IMAGE_STEG_RESPONSE.clone()
}
