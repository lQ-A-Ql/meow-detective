pub(crate) struct UpdateInfo {
    pub current_version: String,
    pub configured: bool,
    pub portable: bool,
    pub available: Option<UpdateRelease>,
}

pub(crate) struct UpdateRelease {
    pub version: String,
    pub notes: String,
    pub schema_compatible: bool,
}

pub(crate) enum UpdatePhase {
    Downloading,
    Verifying,
    Restarting,
}

pub(crate) struct UpdateProgress {
    pub phase: UpdatePhase,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}
