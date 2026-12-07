use prost::Message;
use transport::proto::meow::application::update::v1 as wire;

use crate::app_update::{UpdateInfo, UpdatePhase, UpdateProgress, UpdateRelease};

#[test]
fn update_protocol_preserves_release_identity_and_full_progress_counters() {
    let bytes = super::info(Ok(UpdateInfo {
        current_version: "0.1.1".into(),
        configured: true,
        portable: true,
        available: Some(UpdateRelease {
            version: "0.2.0".into(),
            notes: "release notes".into(),
            schema_compatible: false,
        }),
    }));
    let decoded = wire::UpdateInfoResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::update_info_response::Result::Value(info)) = decoded.result else {
        panic!("update information requires a typed response");
    };
    let release = info.available.unwrap();
    assert_eq!(release.version, "0.2.0");
    assert!(!release.schema_compatible);
    let progress = super::progress(UpdateProgress {
        phase: UpdatePhase::Downloading,
        downloaded_bytes: u64::MAX - 1,
        total_bytes: Some(u64::MAX),
    });
    let decoded = wire::UpdateProgress::decode(progress.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.total_bytes.unwrap() - decoded.downloaded_bytes, 1);
    assert_eq!(decoded.phase, wire::UpdatePhase::Downloading as i32);
    assert_eq!(
        super::progress(UpdateProgress {
            phase: UpdatePhase::Restarting,
            downloaded_bytes: 0,
            total_bytes: None,
        })
        .total_bytes,
        None
    );
}
