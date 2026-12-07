use prost::Message;
use std::io::{self, Write};
use transport::proto::meow::worker::bolt::v1 as wire;

pub(super) fn write(
    response: &wire::ReadResponse,
    limit: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    if response.encoded_len() as u64 > limit {
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, "output limit exceeded").into());
    }
    let bytes = response.encode_to_vec();
    let mut writer = io::stdout().lock();
    writer.write_all(&bytes)?;
    writer.flush()?;
    Ok(())
}
