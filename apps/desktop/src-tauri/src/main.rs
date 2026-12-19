#![cfg_attr(windows, windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    if std::env::args_os().any(|argument| argument == "--internal-bolt-worker") {
        std::process::exit(app_services::evidence::bolt_worker_exit_code());
    }
    if portable_updater::run_if_requested() {
        return;
    }
    app_services::evidence::register_host_worker(
        std::env::current_exe().expect("desktop executable path must be available"),
    )
    .expect("desktop Bolt worker must be registered");
    forensics_desktop_lib::run();
}
