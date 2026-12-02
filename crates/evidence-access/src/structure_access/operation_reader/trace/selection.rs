use std::io;

use domain::structure::{NativeReadSelectedInput, NativeReadSelection, NativeReadSelectionBranch};

use super::{invalid, Trace};

impl Trace {
    pub(in crate::structure_access::operation_reader) fn selected_input(
        &self,
        slot: Option<u32>,
        role: &str,
    ) -> io::Result<Option<NativeReadSelectedInput>> {
        if !self.enabled() {
            return Ok(None);
        }
        Ok(Some(NativeReadSelectedInput {
            sequence: self
                .last_completed
                .ok_or_else(|| invalid("selected native input has no completed event"))?,
            slot,
            role: role.into(),
        }))
    }

    pub(in crate::structure_access::operation_reader) fn select(
        &mut self,
        branch: NativeReadSelectionBranch,
        inputs: Vec<NativeReadSelectedInput>,
    ) -> io::Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let frame = self
            .frames
            .last_mut()
            .ok_or_else(|| invalid("selected native branch has no active operation"))?;
        if frame.selection.is_some() {
            return Err(invalid("native output selection was already recorded"));
        }
        frame.selection = Some(NativeReadSelection { branch, inputs });
        Ok(())
    }
}
