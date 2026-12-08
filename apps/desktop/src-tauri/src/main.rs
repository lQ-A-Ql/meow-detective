#![cfg_attr(windows, windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    if std::env::args_os().any(|argument| argument == "--internal-bolt-worker") {
        std::process::exit(containers_bolt::worker_exit_code());
    }
    if portable_updater::run_if_requested() {
        return;
    }
    evidence_access::bolt_reader_service::register_host_worker(
        std::env::current_exe().expect("desktop executable path must be available"),
    )
    .expect("desktop Bolt worker must be registered");
    forensics_desktop_lib::run();
}
