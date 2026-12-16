//! Shared image-container inspection and bounded statistical image analysis.
//!
//! The crate is deliberately independent of the application: it accepts the
//! complete file bytes, decodes them row by row, and returns a triage report.
//! It never writes files or database rows.

mod analyze;
mod container_report;
mod decode;
mod limits;
mod scan;
mod stats;
mod types;
mod warnings;

/// Shared GIF codec and structural decoder.
pub mod gif_codec {
    pub use gif::streaming_decoder::{
        Block, Decoded, FrameDataType, FrameDecoder, OutputBuffer, StreamingDecoder,
    };
    pub use gif::{
        AnyExtension, ColorOutput, DecodeOptions, Decoder, DecodingError, DecodingFormatError,
        DisposalMethod, Encoder, EncodingError, EncodingFormatError, Extension, ExtensionData,
        Frame, MemoryLimit, Repeat, Version,
    };
}
/// Shared ICO directory and image codec.
pub use ico as ico_codec;
/// Shared WebP container and image-header codec.
pub mod webp_codec {
    pub use image_webp::inspection::{
        read_chunk_header, read_container_header, read_dimensions, WebPRiffChunk,
    };
    pub use image_webp::vp8::{Frame, Vp8Decoder};
    pub use image_webp::{
        ColorType, DecodingError, EncoderParams, EncodingError, LoopCount, UpsamplingMethod,
        WebPDecodeOptions, WebPDecoder, WebPEncoder,
    };
}
/// Shared native JPEG frame-header parser.
pub use jpeg_decoder as jpeg_codec;
/// Shared PNG codec and structural decoder.
pub mod png_codec {
    pub use png::chunk::{
        acTL, bKGD, cHRM, cICP, cLLI, eXIf, fcTL, fdAT, gAMA, iCCP, iTXt, is_critical, is_private,
        mDCV, pHYs, reserved_set, sBIT, sRGB, safe_to_copy, tEXt, tIME, tRNS, zTXt, ChunkType,
        IDAT, IEND, IHDR, PLTE,
    };
    pub use png::text_metadata::{
        EncodableTextChunk, ITXtChunk, TEXtChunk, ZTXtChunk, DECOMPRESSION_LIMIT,
    };
    pub use png::{
        expand_interlaced_row, splat_interlaced_row, Adam7Info, Adam7Variant, AnimationControl,
        BitDepth, BlendOp, CodingIndependentCodePoints, ColorType, Compression,
        ContentLightLevelInfo, DecodeOptions, Decoded, Decoder, DecodingError, DeflateCompression,
        DisposeOp, Encoder, EncodingError, Filter, FrameControl, Info, InterlaceInfo,
        InterlacedRow, Limits, MasteringDisplayColorVolume, OutputInfo, ParameterError,
        PixelDimensions, Reader, ScaledFloat, SourceChromaticities, SrgbRenderingIntent,
        StreamWriter, StreamingDecoder, Transformations, UnfilterBuf, UnfilterRegion, Unit, Writer,
    };
}
/// Shared upstream JPEG segment scanner.
pub use skia_jpeg_scanner as jpeg_segments;
/// Shared BMP parser used by metadata inspection and pixel analysis.
pub use tinybmp as bmp;

pub use analyze::analyze;
pub use container_report::{
    ExifBlockReport, ExifFields, ImageAnalysisReport, ImageAnalysisStatus, ImageFinding,
    ImageFormat, ImageIssueSeverity, ImageSegmentReport, ImageStructureHashes,
    ImageStructureReport, ImageWarning,
};
pub use limits::StegLimits;
pub use types::{
    PlaneKind, StegAssessment, StegBand, StegBlockReport, StegFormat, StegMethod, StegMethodReport,
    StegPlaneReport, StegReport, StegSeverity, StegStatus, StegWarning,
};

#[cfg(test)]
#[path = "../tests/unit/unit_tests.rs"]
mod tests;
