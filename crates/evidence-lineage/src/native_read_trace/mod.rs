mod error;
mod reader;
mod records;
mod storage;
mod writer;

pub use error::NativeTraceError;
pub use reader::{NativeTraceReader, VerifiedNativeTracePage, VerifiedNativeTracePlan};
pub use records::{
    NativeTraceCursor, NativeTraceManifest, NativeTraceOutcome, NativeTracePage, NativeTraceRecord,
};
pub use writer::NativeTraceFactory;

type Result<T> = std::result::Result<T, NativeTraceError>;
