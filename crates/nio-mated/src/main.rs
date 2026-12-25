use nio_mated::{run, DaemonConfig};

#[tokio::main]
async fn main() {
    let config = DaemonConfig::from_env();
    if let Err(err) = run(config).await {
        eprintln!("[nio-mated] {err}");
        std::process::exit(1);
    }
}
