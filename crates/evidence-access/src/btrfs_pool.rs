mod descriptor;
mod discovery;
mod model;
mod observations;
mod reader;
mod registered;

pub use descriptor::{read_descriptor, write_descriptor};
pub use discovery::discover;
pub(crate) use discovery::discover_from_identities;
pub use model::{
    BtrfsPoolMember, BtrfsPoolPlan, BtrfsSourceError, ADAPTER_VERSION, POLICY_VERSION,
};
pub(crate) use observations::append_observations;
pub use reader::open_filesystem;
pub use registered::{open_file, validate_inputs, validate_registered};
pub(crate) use registered::{
    open_file_in_filesystem, open_observed_filesystem, open_registered_filesystem,
};
