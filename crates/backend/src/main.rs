//! The `wol-backend` binary: the HTTP proxy server for web wake-ups.
//!
//! Usage:
//!
//! ```text
//! cargo run -p wol-backend -- --bind 0.0.0.0 --port 8787 --store devices.json
//! ```
//!
//! Or with the helper script: `scripts/run-backend.sh`.

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .init();

    let mut config = wol_backend::Config {
        bind: "0.0.0.0".into(),
        port: 8787,
        store_path: "devices.json".into(),
    };

    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--bind" => {
                i += 1;
                if i < args.len() {
                    config.bind = args[i].clone();
                }
            }
            "--port" => {
                i += 1;
                if i < args.len() {
                    config.port = args[i].parse().unwrap_or(config.port);
                }
            }
            "--store" => {
                i += 1;
                if i < args.len() {
                    config.store_path = args[i].clone();
                }
            }
            "-h" | "--help" => {
                println!(
                    "WOL backend proxy\n\n\
                     --bind <addr>   bind address (default 0.0.0.0)\n\
                     --port <port>   listen port (default 8787)\n\
                     --store <path>  device ledger JSON path (default devices.json)\n"
                );
                return;
            }
            other => {
                eprintln!("未知参数: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    if let Err(e) = wol_backend::run(config) {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}
