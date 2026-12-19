use source_kernel::resources::start_resource_pressure_monitor;

#[test]
fn pressure_monitor_is_process_unique_and_stops_on_drop() {
    let monitor = start_resource_pressure_monitor().unwrap();
    assert_eq!(
        start_resource_pressure_monitor().err().unwrap().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    drop(monitor);
    drop(start_resource_pressure_monitor().unwrap());
}
