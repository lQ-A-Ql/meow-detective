use containers_pst::{mbox::visit_mbox, MboxMessage, PstError};

pub fn parse_mbox(bytes: &[u8]) -> Result<Vec<MboxMessage>, PstError> {
    let mut messages = Vec::new();
    visit_mbox(bytes, true, |record| {
        messages.push(record.message.into());
        Ok(())
    })?;
    Ok(messages)
}
