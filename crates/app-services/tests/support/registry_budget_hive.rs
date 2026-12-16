use testing::builders as cells;

pub struct Hive {
    bytes: Vec<u8>,
    next: u32,
}

impl Hive {
    pub fn new() -> Self {
        let mut bytes = vec![0; 8 * 1024 * 1024];
        cells::initialize_registry_cells(&mut bytes, 32);
        Self { bytes, next: 32 }
    }

    fn cell(&mut self, payload: &[u8]) -> u32 {
        let offset = self.next;
        let length = (payload.len() + 4).next_multiple_of(8);
        cells::allocate_registry_cell(&mut self.bytes, offset, length);
        let start = 4096 + offset as usize + 4;
        self.bytes[start..start + payload.len()].copy_from_slice(payload);
        self.next += length as u32;
        offset
    }

    pub fn value(&mut self, name: &str) -> u32 {
        let encoded = name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let mut payload = vec![0; 20];
        payload[..2].copy_from_slice(b"vk");
        payload[2..4].copy_from_slice(&(encoded.len() as u16).to_le_bytes());
        payload[4..8].copy_from_slice(&0x80000004u32.to_le_bytes());
        payload[8..12].copy_from_slice(&42u32.to_le_bytes());
        payload[12..16].copy_from_slice(&4u32.to_le_bytes());
        payload.extend(encoded);
        self.cell(&payload)
    }

    pub fn key(&mut self, name: &str, children: &[u32], values: &[u32]) -> u32 {
        let mut list = b"li".to_vec();
        list.extend_from_slice(&(children.len() as u16).to_le_bytes());
        list.extend(children.iter().flat_map(|offset| offset.to_le_bytes()));
        let child_list = self.cell(&list);
        let value_list = self.cell(
            &values
                .iter()
                .flat_map(|offset| offset.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        let encoded = name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let mut payload = vec![0; 76];
        payload[..2].copy_from_slice(b"nk");
        for (at, value) in [
            (20, children.len() as u32),
            (28, child_list),
            (36, values.len() as u32),
            (40, value_list),
        ] {
            payload[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        payload[72..74].copy_from_slice(&(encoded.len() as u16).to_le_bytes());
        payload.extend(encoded);
        let parent = self.cell(&payload);
        for child in children {
            let at = 4096 + *child as usize + 4 + 16;
            if let Some(field) = self.bytes.get_mut(at..at + 4) {
                field.copy_from_slice(&parent.to_le_bytes());
            }
        }
        parent
    }

    pub fn finish(mut self, root: u32) -> Vec<u8> {
        self.bytes[0x24..0x28].copy_from_slice(&root.to_le_bytes());
        let checksum = self.bytes[..508]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .fold(0, |sum, word| sum ^ word);
        let checksum = match checksum {
            0 => 1,
            u32::MAX => u32::MAX - 1,
            value => value,
        };
        self.bytes[508..512].copy_from_slice(&checksum.to_le_bytes());
        self.bytes
    }
}
