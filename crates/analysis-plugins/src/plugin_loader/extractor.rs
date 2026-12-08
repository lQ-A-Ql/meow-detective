//! `PluginExtractor`: adapts a loaded plugin DLL to `ArtifactExtractor`
//! (design doc §5.5). Calls are serialized per plugin (Mutex) and wrapped in
//! `catch_unwind`; provenance fields are host-enforced, never plugin-reported.

use super::library::SharedPlugin;
use artifacts_core::{
    ArtifactCompanion, ArtifactContext, ArtifactExtractor, ArtifactSink, ExtractorReport,
};
use domain::ArtifactFamily;
use plugin_api::{MeowCompanionFile, MeowExtractRequest, MeowExtractResponse, MeowStatus};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::io::Read as _;

/// Validated plugin metadata, copied out of the DLL at load time.
pub(crate) struct PluginMeta {
    pub plugin_id: String,
    pub version: String,
    pub display_name: String,
    pub evidence_platform: plugin_api::MeowEvidencePlatform,
    pub families: Vec<String>,
    pub patterns: Vec<PathPattern>,
}

/// Summary metadata projection of a loaded plugin: the fields the M2.5
/// analysis module listing needs without holding the loaded DLL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginModuleMeta {
    pub plugin_id: String,
    pub display_name: String,
    pub plugin_version: String,
    /// `"windows"` or `"linux"` (lower-case wire form of the ABI enum).
    pub evidence_platform: String,
    pub families: Vec<String>,
}

/// Path match pattern from `path_patterns_json` (design doc §3): `*.pf`
/// suffix semantics, slash-delimited values match a normalized path
/// fragment, and remaining values match an exact file name. All forms are
/// case-insensitive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PathPattern {
    Suffix(String),
    PathContains(String),
    ExactName(String),
}

impl PathPattern {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Some(suffix) = trimmed.strip_prefix('*') {
            if suffix.is_empty() {
                None
            } else {
                Some(Self::Suffix(suffix.to_lowercase()))
            }
        } else if trimmed.is_empty() {
            None
        } else if trimmed.contains(['/', '\\']) {
            Some(Self::PathContains(
                trimmed.replace('\\', "/").to_lowercase(),
            ))
        } else {
            Some(Self::ExactName(trimmed.to_lowercase()))
        }
    }

    fn matches(&self, file_path: &str) -> bool {
        match self {
            Self::Suffix(suffix) => file_path.to_lowercase().ends_with(suffix.as_str()),
            Self::PathContains(fragment) => file_path
                .replace('\\', "/")
                .to_lowercase()
                .contains(fragment),
            Self::ExactName(name) => file_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(file_path)
                .eq_ignore_ascii_case(name),
        }
    }
}

pub(crate) fn parse_path_patterns(json: &str) -> Result<Vec<PathPattern>, String> {
    let raw: Vec<String> = serde_json::from_str(json)
        .map_err(|error| format!("path_patterns_json is not a JSON string array: {error}"))?;
    Ok(raw.iter().filter_map(|p| PathPattern::parse(p)).collect())
}

pub(crate) fn parse_families(json: &str) -> Result<Vec<String>, String> {
    serde_json::from_str(json)
        .map_err(|error| format!("families_json is not a JSON string array: {error}"))
}

/// An `ArtifactExtractor` backed by a plugin DLL. The loaded library and
/// metadata and call gate are shared across every loaded instance of a DLL.
#[derive(Clone)]
pub struct PluginExtractor {
    pub(crate) shared: std::sync::Arc<SharedPlugin>,
}

struct PluginInput<'a> {
    file_id: &'a domain::FileEntryId,
    file_path: &'a str,
    data: &'a [u8],
}

impl PluginExtractor {
    pub(crate) fn shared(shared: std::sync::Arc<SharedPlugin>) -> Self {
        Self { shared }
    }

    /// Plugin-reported version string (host-verified present at load time).
    pub fn plugin_version(&self) -> &str {
        &self.shared.version
    }

    /// Evidence platform declared by the plugin in the ABI handshake.
    pub fn evidence_platform(&self) -> plugin_api::MeowEvidencePlatform {
        self.shared.evidence_platform
    }

    /// Declared family whitelist in declaration order.
    pub fn declared_families(&self) -> &[String] {
        &self.shared.declared_families
    }

    /// Summary metadata projection used by the M2.5 module listing.
    pub fn module_meta(&self) -> PluginModuleMeta {
        PluginModuleMeta {
            plugin_id: self.shared.id.to_string(),
            display_name: self.shared.display_name.to_string(),
            plugin_version: self.shared.version.clone(),
            evidence_platform: match self.shared.evidence_platform {
                plugin_api::MeowEvidencePlatform::Windows => "windows",
                plugin_api::MeowEvidencePlatform::Linux => "linux",
            }
            .to_string(),
            families: self.shared.declared_families.clone(),
        }
    }

    pub fn run_buffered(
        &self,
        file_id: &domain::FileEntryId,
        file_path: &str,
        data: &[u8],
        companions: &[ArtifactCompanion],
        sink: &mut dyn ArtifactSink,
    ) -> Result<ExtractorReport, String> {
        let _serial = self
            .shared
            .call_lock
            .lock()
            .map_err(|_| format!("plugin {} call lock poisoned", self.shared.id))?;
        let input = PluginInput {
            file_id,
            file_path,
            data,
        };
        let response = self.call_extract(&input, companions)?;
        self.handle_response(response, &input, sink)
    }

    fn call_extract(
        &self,
        ctx: &PluginInput<'_>,
        companions: &[ArtifactCompanion],
    ) -> Result<MeowExtractResponse, String> {
        let file_path = CString::new(ctx.file_path)
            .map_err(|_| format!("plugin {} path is not UTF-8-clean", self.shared.id))?;
        let file_id = CString::new(ctx.file_id.0.as_str())
            .map_err(|_| format!("plugin {} file id is not UTF-8-clean", self.shared.id))?;
        let companion_paths = companions
            .iter()
            .map(|companion| CString::new(companion.file_path.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                format!(
                    "plugin {} companion path is not UTF-8-clean",
                    self.shared.id
                )
            })?;
        let companion_ids = companions
            .iter()
            .map(|companion| CString::new(companion.file_id.0.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| format!("plugin {} companion id is not UTF-8-clean", self.shared.id))?;
        let companion_abi = companions
            .iter()
            .enumerate()
            .map(|(index, companion)| MeowCompanionFile {
                struct_size: std::mem::size_of::<MeowCompanionFile>() as u32,
                file_path: companion_paths[index].as_ptr().cast(),
                file_id: companion_ids[index].as_ptr().cast(),
                data: companion.data.as_ptr(),
                data_len: companion.data.len() as u64,
            })
            .collect::<Vec<_>>();
        let request = MeowExtractRequest {
            struct_size: std::mem::size_of::<MeowExtractRequest>() as u32,
            file_path: file_path.as_ptr().cast(),
            file_id: file_id.as_ptr().cast(),
            data: ctx.data.as_ptr(),
            data_len: ctx.data.len() as u64,
            companions: if companion_abi.is_empty() {
                std::ptr::null()
            } else {
                companion_abi.as_ptr()
            },
            companion_count: companion_abi.len() as u64,
        };
        let extract = self.shared.library.extract_fn();
        // SAFETY: every request pointer references host-owned buffers that
        // outlive the call; the contract forbids the plugin from retaining
        // them. catch_unwind keeps a plugin panic from killing the batch.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            extract(&request)
        }));
        outcome.map_err(|_| format!("plugin {} panicked during extract", self.shared.id))
    }

    fn handle_response(
        &self,
        response: MeowExtractResponse,
        ctx: &PluginInput<'_>,
        sink: &mut dyn ArtifactSink,
    ) -> Result<ExtractorReport, String> {
        let buffers = self.take_buffers(&response);
        if response.status != MeowStatus::Ok {
            let detail = buffers
                .error
                .unwrap_or_else(|| "no error message".to_string());
            return Err(format!(
                "plugin {} returned {:?}: {}",
                self.shared.id, response.status, detail
            ));
        }
        let payload = buffers
            .payload
            .ok_or_else(|| format!("plugin {} returned Ok without a payload", self.shared.id))?;
        let text = String::from_utf8(payload)
            .map_err(|_| format!("plugin {} payload is not UTF-8", self.shared.id))?;
        let parsed: PluginPayload = serde_json::from_str(&text).map_err(|error| {
            format!(
                "plugin {} payload is not valid JSON: {error}",
                self.shared.id
            )
        })?;
        Ok(self.write_payload(parsed, ctx, sink))
    }

    pub(crate) fn take_buffers(&self, response: &MeowExtractResponse) -> ResponseBuffers {
        ResponseBuffers {
            payload: self.take_payload(response),
            error: self.take_error_message(response),
        }
    }

    fn take_payload(&self, response: &MeowExtractResponse) -> Option<Vec<u8>> {
        if response.payload.is_null() || response.payload_len == 0 {
            return None;
        }
        // SAFETY: contract §3 — payload is plugin-allocated with payload_len
        // bytes; we copy it, then return the exact pointer/length pair to the
        // plugin's own free function (who allocates, frees).
        let bytes =
            unsafe { std::slice::from_raw_parts(response.payload, response.payload_len as usize) }
                .to_vec();
        // SAFETY: exact pointer/length pair handed to us by the plugin above.
        unsafe { (self.shared.library.free_buffer_fn())(response.payload, response.payload_len) };
        Some(bytes)
    }

    fn take_error_message(&self, response: &MeowExtractResponse) -> Option<String> {
        if response.error_message.is_null() {
            return None;
        }
        // SAFETY: contract — error_message is NUL-terminated and
        // plugin-allocated; the freed length covers the NUL terminator the
        // plugin allocated.
        let (text, len) = unsafe {
            let message = std::ffi::CStr::from_ptr(response.error_message.cast());
            (
                message.to_string_lossy().into_owned(),
                message.to_bytes_with_nul().len() as u64,
            )
        };
        // SAFETY: exact pointer/length pair allocated by the plugin.
        unsafe { (self.shared.library.free_buffer_fn())(response.error_message, len) };
        Some(text)
    }

    fn write_payload(
        &self,
        payload: PluginPayload,
        ctx: &PluginInput<'_>,
        sink: &mut dyn ArtifactSink,
    ) -> ExtractorReport {
        let mut report = ExtractorReport {
            artifacts_found: 0,
            timeline_events: 0,
            errors: payload.warnings,
        };
        for warning in &report.errors {
            tracing::warn!("plugin {}: {}", self.shared.id, warning);
        }
        for artifact in payload.artifacts {
            self.write_artifact(artifact, ctx, sink, &mut report);
        }
        for event in payload.timeline_events {
            self.write_timeline_event(event, ctx, sink, &mut report, payload.times_are_local);
        }
        report
    }

    fn write_artifact(
        &self,
        parsed: PayloadArtifact,
        ctx: &PluginInput<'_>,
        sink: &mut dyn ArtifactSink,
        report: &mut ExtractorReport,
    ) {
        if !self.shared.families.contains(&parsed.family) {
            let warning = format!(
                "plugin {} emitted undeclared family '{}'; artifact dropped",
                self.shared.id, parsed.family
            );
            tracing::warn!("{warning}");
            report.errors.push(warning);
            return;
        }
        let mut artifact = artifacts_core::new_artifact(
            &parsed.family,
            parsed.title,
            parsed.summary,
            Some(ctx.file_id),
            parsed.attrs,
        );
        // Host-enforced provenance (contract §4/§5.5): plugin-reported
        // provenance is never trusted.
        artifact.source_object_id = Some(ctx.file_id.clone());
        artifact.extractor_id = Some(self.shared.id.to_string());
        artifact.extractor_version = Some(self.shared.version.clone());
        artifact.source_attribution = Some(ctx.file_path.to_string());
        artifact.confidence = parsed.confidence;
        sink.write_artifact(artifact);
        report.artifacts_found += 1;
    }

    fn write_timeline_event(
        &self,
        parsed: PayloadTimelineEvent,
        ctx: &PluginInput<'_>,
        sink: &mut dyn ArtifactSink,
        report: &mut ExtractorReport,
        times_are_local: bool,
    ) {
        // Plugins that only know the host's wall clock (e.g. panel logs with
        // no zone info) declare `timesAreLocal` in the payload; the host marks
        // the event and the analysis layer converts it with the resolved host
        // timezone before persistence.
        let timestamp = if times_are_local {
            chrono::NaiveDateTime::parse_from_str(&parsed.timestamp_utc, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|naive| naive.and_utc())
        } else {
            chrono::DateTime::parse_from_rfc3339(&parsed.timestamp_utc)
                .map(|ts| ts.with_timezone(&chrono::Utc))
        };
        let Ok(timestamp) = timestamp else {
            let warning = format!(
                "plugin {} emitted invalid timestampUtc '{}'; event dropped",
                self.shared.id, parsed.timestamp_utc
            );
            tracing::warn!("{warning}");
            report.errors.push(warning);
            return;
        };
        let mut event = artifacts_core::new_timeline_event(
            ctx.file_id,
            &parsed.event_type,
            timestamp,
            parsed.event_type.clone(),
            parsed.description,
            parsed.attrs,
        );
        if times_are_local {
            event.attrs.insert(
                "naiveLocalTime".to_string(),
                serde_json::Value::String(parsed.timestamp_utc.clone()),
            );
        }
        // Host-enforced provenance, same as artifacts.
        event.parser_id = Some(self.shared.id.to_string());
        event.parser_version = Some(self.shared.version.clone());
        event.source_attribution = Some(ctx.file_path.to_string());
        sink.write_timeline_event(event);
        report.timeline_events += 1;
    }
}

impl ArtifactExtractor for PluginExtractor {
    fn id(&self) -> &'static str {
        self.shared.id
    }

    fn display_name(&self) -> &'static str {
        self.shared.display_name
    }

    fn family(&self) -> ArtifactFamily {
        ArtifactFamily {
            name: self.shared.primary_family.clone(),
            description: Some(format!(
                "{} v{} (DLL plugin)",
                self.shared.display_name, self.shared.version
            )),
        }
    }

    fn supports_path(&self, file_path: &str) -> bool {
        self.shared
            .patterns
            .iter()
            .any(|pattern| pattern.matches(file_path))
    }

    fn run(
        &self,
        ctx: ArtifactContext<'_>,
        sink: &mut dyn ArtifactSink,
    ) -> Result<ExtractorReport, String> {
        self.run_with_companions(ctx, &[], sink)
    }

    fn run_with_companions(
        &self,
        mut ctx: ArtifactContext<'_>,
        companions: &[ArtifactCompanion],
        sink: &mut dyn ArtifactSink,
    ) -> Result<ExtractorReport, String> {
        let mut data = Vec::new();
        ctx.reader
            .read_to_end(&mut data)
            .map_err(|error| format!("plugin {} failed to read input: {error}", self.shared.id))?;
        self.run_buffered(&ctx.file_id, &ctx.file_path, &data, companions, sink)
    }
}

pub(crate) struct ResponseBuffers {
    pub(crate) payload: Option<Vec<u8>>,
    pub(crate) error: Option<String>,
}

/// Extraction payload schema (design doc §4). Unknown fields are ignored so
/// the payload can evolve without an ABI bump.
#[derive(Debug, Deserialize)]
struct PluginPayload {
    #[serde(default)]
    artifacts: Vec<PayloadArtifact>,
    #[serde(default, rename = "timelineEvents")]
    timeline_events: Vec<PayloadTimelineEvent>,
    #[serde(default)]
    warnings: Vec<String>,
    /// Plugin declares its event timestamps are the host's wall clock without
    /// a zone; the analysis layer converts them with the resolved host
    /// timezone before persistence.
    #[serde(default, rename = "timesAreLocal")]
    times_are_local: bool,
}

#[derive(Debug, Deserialize)]
struct PayloadArtifact {
    family: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    summary: String,
    confidence: Option<f32>,
    #[serde(default)]
    attrs: BTreeMap<String, Value>,
}

#[derive(Debug, Deserialize)]
struct PayloadTimelineEvent {
    #[serde(rename = "timestampUtc")]
    timestamp_utc: String,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    attrs: BTreeMap<String, Value>,
}
