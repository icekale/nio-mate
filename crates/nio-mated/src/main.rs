use nio_mated::{helper, run, DaemonConfig};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some(helper::VISIT) => helper::visit(),
        Some(helper::LOGIN) => helper::login(),
        _ => serve(),
    }
}

#[tokio::main]
async fn serve() {
    let config = DaemonConfig::from_env();
    if let Err(err) = run(config).await {
        eprintln!("[nio-mated] {err}");
        std::process::exit(1);
    }
}
