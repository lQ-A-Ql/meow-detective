//! Pure domain models for image metadata, container structure, and
//! statistical steganography inspection reports.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Jpeg,
    Png,
    Webp,
    Gif,
    Bmp,
    Ico,
    Tiff,
}

impl ImageFormat {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Tiff => "tiff",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageAnalysisStatus {
    Present,
    Absent,
    Unsupported,
    Corrupt,
    Oversized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageIssueSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ImageWarning {
    pub code: &'static str,
    pub severity: ImageIssueSeverity,
    pub message: &'static str,
    pub offset: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ImageFinding {
    pub code: &'static str,
    pub severity: ImageIssueSeverity,
    pub offset: Option<u64>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ExifFields {
    pub orientation: Option<u16>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub software: Option<String>,
    pub date_time_original: Option<String>,
    pub create_date: Option<String>,
    pub modify_date: Option<String>,
    pub lens_model: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude: Option<f64>,
    pub gps_date_time: Option<String>,
}

impl ExifFields {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.field_count() == 0
    }

    #[must_use]
    pub fn field_count(&self) -> u32 {
        [
            self.orientation.is_some(),
            self.make.is_some(),
            self.model.is_some(),
            self.software.is_some(),
            self.date_time_original.is_some(),
            self.create_date.is_some(),
            self.modify_date.is_some(),
            self.lens_model.is_some(),
            self.latitude.is_some(),
            self.longitude.is_some(),
            self.altitude.is_some(),
            self.gps_date_time.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count() as u32
    }
}

#[derive(Debug, Clone)]
pub struct ExifBlockReport {
    pub source: &'static str,
    pub offset: u64,
    pub length: u64,
    pub decoded: bool,
    pub field_count: u32,
    pub warnings: Vec<ImageWarning>,
}

#[derive(Debug, Clone, Default)]
pub struct ImageStructureHashes {
    pub whole_file_sha256: Option<String>,
    pub trailing_sha256: Option<String>,
    pub trailing_hashed_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ImageSegmentReport {
    pub kind: String,
    pub offset: u64,
    pub length: u64,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImageStructureReport {
    pub declared_end: Option<u64>,
    pub trailing_bytes: Option<u64>,
    pub truncated: bool,
    pub segments: Vec<ImageSegmentReport>,
    pub segment_count: u32,
    pub segments_truncated: bool,
    pub findings: Vec<ImageFinding>,
    pub hashes: ImageStructureHashes,
}

#[derive(Debug, Clone)]
pub struct ImageAnalysisReport {
    pub format: Option<ImageFormat>,
    pub status: ImageAnalysisStatus,
    pub dimensions: Option<(u32, u32)>,
    pub exif: ExifFields,
    pub exif_blocks: Vec<ExifBlockReport>,
    pub warnings: Vec<ImageWarning>,
    pub structure: Option<ImageStructureReport>,
    pub bytes_read: u64,
}

impl ImageAnalysisReport {
    #[must_use]
    pub fn empty(status: ImageAnalysisStatus) -> Self {
        Self {
            format: None,
            status,
            dimensions: None,
            exif: ExifFields::default(),
            exif_blocks: Vec::new(),
            warnings: Vec::new(),
            structure: None,
            bytes_read: 0,
        }
    }

    /// True when the report carries fields worth persisting as an artifact.
    #[must_use]
    pub fn has_forensic_content(&self) -> bool {
        if self
            .exif_blocks
            .iter()
            .any(|block| block.decoded && block.field_count > 0)
        {
            return true;
        }
        if !self.warnings.is_empty() {
            return true;
        }
        let Some(structure) = self.structure.as_ref() else {
            return false;
        };
        structure.truncated
            || structure.findings.iter().any(|finding| {
                matches!(
                    finding.severity,
                    ImageIssueSeverity::Warning | ImageIssueSeverity::Error
                )
            })
    }
}

/// Container format accepted by the steganography analyser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StegFormat {
    Png,
    Bmp,
}

impl StegFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Bmp => "bmp",
        }
    }

    /// Maps a magic-detected MIME type to a supported container.
    pub fn from_magic_mime(mime: &str) -> Option<Self> {
        match mime.trim().to_ascii_lowercase().as_str() {
            "image/png" => Some(Self::Png),
            "image/bmp" => Some(Self::Bmp),
            _ => None,
        }
    }
}

impl fmt::Display for StegFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Outcome of one steganography analysis request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StegStatus {
    Completed,
    Unsupported,
    Oversized,
    Corrupt,
}

/// One statistical detector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StegMethod {
    ChiSquare,
    Rs,
    Spa,
}

impl StegMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChiSquare => "chiSquare",
            Self::Rs => "rs",
            Self::Spa => "spa",
        }
    }
}

/// Triage band derived from the fused 0..100 score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StegBand {
    Low,
    Medium,
    High,
    Inconclusive,
}

impl StegBand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Inconclusive => "inconclusive",
        }
    }
}

/// Sample plane that was actually analysed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaneKind {
    Gray,
    Red,
    Green,
    Blue,
    Index,
}

impl PlaneKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Red => "r",
            Self::Green => "g",
            Self::Blue => "b",
            Self::Index => "index",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StegSeverity {
    Info,
    Warning,
}

/// Bounded, stable-code warning emitted during analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StegWarning {
    pub code: &'static str,
    pub severity: StegSeverity,
    pub message: String,
}

/// Evidence produced by one detector on one plane or block.
#[derive(Debug, Clone)]
pub struct StegMethodReport {
    pub method: StegMethod,
    /// Raw estimate: chi-square p-value, RS rate, or SPA rate.
    pub estimate: Option<f64>,
    /// Normalized suspicion score in 0..100.
    pub score: Option<f64>,
    pub samples: u64,
}

/// Fused assessment for a plane or for the whole image.
#[derive(Debug, Clone)]
pub struct StegAssessment {
    pub score: Option<f64>,
    pub band: StegBand,
    pub methods_used: u8,
    pub methods: Vec<StegMethodReport>,
}

#[derive(Debug, Clone)]
pub struct StegPlaneReport {
    pub plane: PlaneKind,
    pub samples: u64,
    pub unique_values: u32,
    pub assessment: Option<StegAssessment>,
}

/// Local hotspot for blocks whose fused score reached at least 10.
#[derive(Debug, Clone)]
pub struct StegBlockReport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub plane: PlaneKind,
    pub score: f64,
    pub band: StegBand,
    pub methods_used: u8,
}

/// Complete analysis result. Status-only failures leave the evidence vectors empty.
#[derive(Debug, Clone)]
pub struct StegReport {
    pub status: StegStatus,
    pub format: Option<StegFormat>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub planes: Vec<StegPlaneReport>,
    pub global: Option<StegAssessment>,
    pub dominant_plane: Option<PlaneKind>,
    pub blocks: Vec<StegBlockReport>,
    pub blocks_scored: u32,
    pub blocks_total: u32,
    pub warnings: Vec<StegWarning>,
    pub reason: Option<&'static str>,
}

impl StegReport {
    pub fn failed(
        status: StegStatus,
        format: Option<StegFormat>,
        dims: Option<(u32, u32)>,
        reason: &'static str,
    ) -> Self {
        Self {
            status,
            format,
            width: dims.map(|(w, _)| w),
            height: dims.map(|(_, h)| h),
            planes: Vec::new(),
            global: None,
            dominant_plane: None,
            blocks: Vec::new(),
            blocks_scored: 0,
            blocks_total: 0,
            warnings: Vec::new(),
            reason: Some(reason),
        }
    }
}
