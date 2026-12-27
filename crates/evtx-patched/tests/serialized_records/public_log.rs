use evtx::{EvtxFileHeader, EvtxParser, ParserSettings};
use std::{fs::File, path::Path, sync::Arc};

fn system_log() -> File {
    File::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/evtx/system.evtx"),
    )
    .unwrap()
}

#[test]
fn system_log_preserves_record_order_and_binary_values() {
    let mut parser = EvtxParser::from_read_seek(system_log())
        .unwrap()
        .with_configuration(ParserSettings::default().num_threads(1));
    let xml = parser
        .records()
        .take(10)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(xml.len(), 10);
    assert!(xml[0].data.contains("<Binary></Binary>"));
    assert!(
        xml[1]
            .data
            .contains("<Binary>E107070003000C00110010001C00D6000000000000000000</Binary>")
    );

    let mut parallel = EvtxParser::from_read_seek(system_log())
        .unwrap()
        .with_configuration(ParserSettings::default().num_threads(2));
    let mut records = parallel.records_json_value();
    for (index, record) in xml.iter().enumerate() {
        let json = records.next().unwrap().unwrap();
        assert_eq!(record.event_record_id, index as u64 + 1);
        assert_eq!(record.event_record_id, json.event_record_id);
        assert!(json.data["Event"].is_object());
    }
}

#[test]
fn first_chunk_stops_at_the_last_complete_record() {
    let header = EvtxFileHeader::from_stream(&mut system_log()).unwrap();
    assert_eq!(
        header.header_block_size as usize,
        super::EVTX_FILE_HEADER_SIZE
    );
    assert_eq!(header.major_version, 3);
    let mut first = EvtxParser::from_read_seek(system_log())
        .unwrap()
        .into_chunks()
        .next()
        .unwrap()
        .unwrap();
    assert!(first.validate_checksum());
    let count = |data: &mut evtx::EvtxChunkData| {
        let mut chunk = data.parse(Arc::new(ParserSettings::default())).unwrap();
        chunk
            .iter()
            .try_fold(0usize, |n, item| item.map(|_| n + 1))
            .unwrap()
    };
    let expected = count(&mut first);
    assert!(expected > 0);
    first.header.last_event_record_id += 100;
    first.header.free_space_offset = super::EVTX_CHUNK_SIZE as u32;
    assert_eq!(count(&mut first), expected);
}
