use super::{read_member, read_plan, MdRaidMember, MdRaidMemberMetadata, ParityState};

impl ParityState {
    pub(super) fn read_column_buffer(
        &self,
        members: &mut [MdRaidMember],
        metadata: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        relative_offset: u64,
        column: usize,
        count: usize,
    ) -> std::io::Result<Vec<u8>> {
        let mut output = vec![0u8; count];
        self.read_column(
            members,
            metadata,
            slots,
            relative_offset,
            column,
            &mut output,
        )?;
        Ok(output)
    }

    pub(super) fn read_column(
        &self,
        members: &mut [MdRaidMember],
        metadata: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        relative_offset: u64,
        column: usize,
        output: &mut [u8],
    ) -> std::io::Result<()> {
        let input = read_plan::leaf(
            metadata,
            slots,
            column,
            relative_offset,
            output.len() as u64,
        )?;
        read_member(members, slots, column, input.source_offset, output)
    }
}
