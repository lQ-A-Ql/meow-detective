pub fn init() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_writer(std::io::stderr)
                .with_env_filter("off,source_kernel::resource_budget=debug")
                .finish(),
        )
        .expect("resource admission tracing must initialize");
    });
}
