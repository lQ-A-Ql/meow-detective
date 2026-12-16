use std::{io, sync::Arc};

use domain::structure::{
    ByteRange, NativeReadSelectedInput, NativeReadSelectionBranch, OperationInput,
};
use fs_lvm::mdraid::MdReadHelper;
use fs_lvm::mdraid::NativeRecoveryBranch;
use fs_lvm::mdraid::NativeRecoverySelection;

use super::{invalid, Executor, NativeBranch};

impl Executor<'_> {
    pub(super) fn selected_input(
        &mut self,
        input: &OperationInput,
        selected: ByteRange,
        branch: Option<NativeBranch>,
    ) -> io::Result<(Arc<Vec<u8>>, Option<NativeReadSelectedInput>)> {
        let slot = branch.as_ref().and_then(|branch| branch.slot);
        let bytes = self.input_with_branch(input, selected, branch)?;
        let witness = self.trace.selected_input(slot, &input.role)?;
        Ok((bytes, witness))
    }

    pub(super) fn select_recovery(
        &mut self,
        selected: NativeRecoverySelection,
        helpers: &[MdReadHelper],
        reads: &[Option<NativeReadSelectedInput>],
    ) -> io::Result<()> {
        if !self.trace.enabled() {
            return Ok(());
        }
        let inputs = selected
            .helper_slots
            .iter()
            .map(|slot| {
                let index = helpers
                    .iter()
                    .position(|helper| helper.input.slot == *slot)
                    .ok_or_else(|| {
                        invalid("selected recovery slot is outside the native helpers")
                    })?;
                reads
                    .get(index)
                    .and_then(Option::as_ref)
                    .cloned()
                    .ok_or_else(|| invalid("selected recovery helper has no successful event"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let branch = match selected.branch {
            NativeRecoveryBranch::Direct => NativeReadSelectionBranch::Direct,
            NativeRecoveryBranch::Xor => NativeReadSelectionBranch::Xor,
            NativeRecoveryBranch::Raid6P => NativeReadSelectionBranch::Raid6P,
            NativeRecoveryBranch::Raid6Q => NativeReadSelectionBranch::Raid6Q,
            NativeRecoveryBranch::Raid6Pq => NativeReadSelectionBranch::Raid6Pq,
        };
        self.trace.select(branch, inputs)
    }
}
