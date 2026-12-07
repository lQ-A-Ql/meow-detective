mod edits;
mod preflight;
pub use edits::*;
pub use preflight::preflight;

use crate::{proto::meow::emulation::v1 as wire, CommandError};
use prost::Message;

pub fn action(value: i32) -> Result<domain::emulation::EmulationBypassAction, CommandError> {
    match wire::BypassAction::try_from(value) {
        Ok(wire::BypassAction::ClearPassword) => {
            Ok(domain::emulation::EmulationBypassAction::ClearPassword)
        }
        Ok(wire::BypassAction::EnableAndClearPassword) => {
            Ok(domain::emulation::EmulationBypassAction::EnableAndClearPassword)
        }
        _ => Err(CommandError::invalid_input("bypass action is invalid")),
    }
}

macro_rules! response {
    ($function:ident, $message:ident, $module:ident, $value:ty) => {
        pub fn $function(result: Result<$value, CommandError>) -> Vec<u8> {
            use wire::$module::Result;
            wire::$message {
                result: Some(match result {
                    Ok(value) => Result::Value(value),
                    Err(error) => Result::Error(crate::rpc::error(error)),
                }),
            }
            .encode_to_vec()
        }
    };
}

response!(
    session_response,
    SessionResponse,
    session_response,
    wire::SessionStatus
);
response!(
    list_response,
    ListSessionsResponse,
    list_sessions_response,
    wire::Sessions
);
response!(
    preflight_response,
    PreflightResponse,
    preflight_response,
    wire::Preflight
);
response!(
    accounts_response,
    BypassAccountsResponse,
    bypass_accounts_response,
    wire::BypassAccounts
);
response!(
    linux_accounts_response,
    LinuxAccountsResponse,
    linux_accounts_response,
    wire::LinuxAccounts
);
response!(
    bypass_response,
    BypassResponse,
    bypass_response,
    wire::BypassResult
);
response!(
    osdata_response,
    OsdataCleanupResponse,
    osdata_cleanup_response,
    wire::OsdataCleanupResult
);
response!(
    linux_bypass_response,
    LinuxBypassResponse,
    linux_bypass_response,
    wire::LinuxBypassResult
);
response!(
    inspection_response,
    LinuxBypassInspectionResponse,
    linux_bypass_inspection_response,
    wire::LinuxBypassInspection
);
response!(
    efi_response,
    EfiFallbackResponse,
    efi_fallback_response,
    wire::EfiFallbackResult
);
response!(
    repair_response,
    FsRepairResponse,
    fs_repair_response,
    wire::FsRepairResult
);
