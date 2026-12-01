use crate::{EmulationError, VmdkAdapter};
use std::collections::{BTreeMap, BTreeSet};

const SCSI: [(&str, &str, &str); 15] = [
    ("scsi0:0.fileName", "scsi0:0.deviceType", "scsi0:0.present"),
    ("scsi0:1.fileName", "scsi0:1.deviceType", "scsi0:1.present"),
    ("scsi0:2.fileName", "scsi0:2.deviceType", "scsi0:2.present"),
    ("scsi0:3.fileName", "scsi0:3.deviceType", "scsi0:3.present"),
    ("scsi0:4.fileName", "scsi0:4.deviceType", "scsi0:4.present"),
    ("scsi0:5.fileName", "scsi0:5.deviceType", "scsi0:5.present"),
    ("scsi0:6.fileName", "scsi0:6.deviceType", "scsi0:6.present"),
    ("scsi0:8.fileName", "scsi0:8.deviceType", "scsi0:8.present"),
    ("scsi0:9.fileName", "scsi0:9.deviceType", "scsi0:9.present"),
    (
        "scsi0:10.fileName",
        "scsi0:10.deviceType",
        "scsi0:10.present",
    ),
    (
        "scsi0:11.fileName",
        "scsi0:11.deviceType",
        "scsi0:11.present",
    ),
    (
        "scsi0:12.fileName",
        "scsi0:12.deviceType",
        "scsi0:12.present",
    ),
    (
        "scsi0:13.fileName",
        "scsi0:13.deviceType",
        "scsi0:13.present",
    ),
    (
        "scsi0:14.fileName",
        "scsi0:14.deviceType",
        "scsi0:14.present",
    ),
    (
        "scsi0:15.fileName",
        "scsi0:15.deviceType",
        "scsi0:15.present",
    ),
];
const IDE: [(&str, &str, &str); 2] = [
    ("ide0:0.fileName", "ide0:0.deviceType", "ide0:0.present"),
    ("ide0:1.fileName", "ide0:1.deviceType", "ide0:1.present"),
];

pub(crate) fn slots(adapter: VmdkAdapter) -> &'static [(&'static str, &'static str, &'static str)] {
    match adapter {
        VmdkAdapter::Ide => &IDE,
        VmdkAdapter::LsiLogic => &SCSI,
    }
}

pub(crate) fn validate(settings: &BTreeMap<String, String>) -> Result<(), EmulationError> {
    let scsi = settings.contains_key("scsi0:0.fileName");
    let ide = settings.contains_key("ide0:0.fileName");
    if scsi == ide {
        return Err(super::vmx::invalid_vmx(
            "evidence media must use one controller",
        ));
    }
    let adapter = if scsi {
        VmdkAdapter::LsiLogic
    } else {
        VmdkAdapter::Ide
    };
    let selected = slots(adapter);
    let mut paths = BTreeSet::new();
    let mut gap = false;
    let mut allowed = BTreeSet::new();
    for (file, device, present) in selected {
        allowed.extend([*file, *device, *present]);
        let Some(path) = settings.get(*file) else {
            gap = true;
            if settings.contains_key(*device) || settings.contains_key(*present) {
                return Err(super::vmx::invalid_vmx("incomplete disk attachment"));
            }
            continue;
        };
        if gap || !paths.insert(path.replace('\\', "/").to_ascii_lowercase()) {
            return Err(super::vmx::invalid_vmx(
                "disk attachments contain gaps or duplicate media",
            ));
        }
        super::vmx::validate_relative_path(path)?;
        if settings.get(*device).map(String::as_str) != Some("disk")
            || settings.get(*present).map(String::as_str) != Some("TRUE")
        {
            return Err(super::vmx::invalid_vmx("disk attachment is incomplete"));
        }
    }
    if scsi {
        allowed.extend(["scsi0.present", "scsi0.virtualDev"]);
        if settings.get("scsi0.present").map(String::as_str) != Some("TRUE")
            || settings.get("scsi0.virtualDev").map(String::as_str) != Some("lsilogic")
        {
            return Err(super::vmx::invalid_vmx("SCSI controller is incomplete"));
        }
    }
    for key in settings
        .keys()
        .filter(|key| key.starts_with("scsi") || key.starts_with("ide0"))
    {
        if !allowed.contains(key.as_str()) {
            return Err(super::vmx::invalid_vmx("unplanned evidence disk setting"));
        }
    }
    Ok(())
}
