use std::sync::mpsc;

use prost::Message;
use tauri::ipc::{Channel, InvokeResponseBody};
use transport::proto::meow::events::{
    lifecycle::v1::StructureRunChanged,
    v1::{event_frame::Payload, EventFrame},
};

use super::EventStreams;

fn channel() -> (Channel<InvokeResponseBody>, mpsc::Receiver<Vec<u8>>) {
    let (sender, receiver) = mpsc::channel();
    (
        Channel::new(move |body| {
            let InvokeResponseBody::Raw(bytes) = body else {
                panic!("application events require a raw channel body");
            };
            sender.send(bytes).unwrap();
            Ok(())
        }),
        receiver,
    )
}

fn event() -> EventFrame {
    EventFrame {
        event_id: "event-1".into(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        payload: Some(Payload::StructureRunChanged(StructureRunChanged {
            case_id: "case-1".into(),
            run_id: "run-1".into(),
            attempt_id: "attempt-2".into(),
            attempt_number: 2,
            sequence: u64::MAX,
            scope: Some(
                transport::proto::meow::events::lifecycle::v1::structure_run_changed::Scope::Run(
                    transport::proto::meow::events::lifecycle::v1::StructureRunRoot {},
                ),
            ),
        })),
    }
}

#[test]
fn binary_events_preserve_sequences_and_replace_the_previous_subscription() {
    let streams = EventStreams::default();
    let (first, first_receiver) = channel();
    let first_id = streams.subscribe("main", first).unwrap();
    let original = event();
    streams.send(original.clone()).unwrap();
    let bytes = first_receiver.recv().unwrap();
    assert_eq!(EventFrame::decode(bytes.as_slice()).unwrap(), original);
    let frame = EventFrame::decode(bytes.as_slice()).unwrap();
    let Some(Payload::StructureRunChanged(signal)) = frame.payload else {
        panic!("the event kind must remain structure_run_changed");
    };
    assert_eq!(signal.sequence, u64::MAX);
    if let Some(path) = std::env::var_os("FORENSICS_EVENT_PROTO_OUTPUT") {
        std::fs::write(path, bytes).unwrap();
    }
    let (second, second_receiver) = channel();
    let second_id = streams.subscribe("main", second).unwrap();
    assert_ne!(first_id, second_id);
    assert!(!streams.unsubscribe("main", &first_id));
    assert!(!streams.unsubscribe("other", &second_id));
    streams.send(event()).unwrap();
    assert!(first_receiver.try_recv().is_err());
    assert!(second_receiver.recv().is_ok());
    assert!(streams.unsubscribe("main", &second_id));
    assert!(!streams.unsubscribe("main", &second_id));
    streams.send(event()).unwrap();
    assert!(second_receiver.try_recv().is_err());
}

#[test]
fn application_events_accept_one_main_window_owner_and_release_on_shutdown() {
    let streams = EventStreams::default();
    let (subscriber, _) = channel();
    assert!(streams.subscribe("other", subscriber).is_err());
    let (subscriber, receiver) = channel();
    streams.subscribe("main", subscriber).unwrap();
    streams.close();
    streams.send(event()).unwrap();
    assert!(receiver.recv().is_err());
}
