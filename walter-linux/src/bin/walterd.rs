fn main() {
    if let Err(error) = walter_linux::backend::run_daemon() {
        eprintln!("walterd: {error}");
        std::process::exit(1);
    }
}
