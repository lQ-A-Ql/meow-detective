mod accounts;
mod bypass;
mod lifecycle;
mod preflight;
mod repairs;
mod support;
mod worker;

pub use accounts::{get_emulation_bypass_accounts, get_emulation_linux_accounts};
pub use bypass::{apply_emulation_bypass, apply_emulation_linux_bypass, cleanup_emulation_osdata};
pub use lifecycle::{
    get_emulation_status, launch_emulation, list_emulation_sessions, prepare_emulation,
    release_emulation,
};
pub use preflight::get_emulation_preflight;
pub use repairs::{
    inspect_emulation_linux_bypass, install_emulation_efi_fallback, repair_emulation_fs_journals,
};

#[cfg(test)]
#[path = "../../../tests/unit/commands/emulation_commands.rs"]
mod tests;
