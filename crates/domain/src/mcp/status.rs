use std::net::SocketAddr;

use super::HostPolicy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostStatus {
    pub policy: HostPolicy,
    pub listener: Option<SocketAddr>,
    pub last_error: Option<String>,
}
