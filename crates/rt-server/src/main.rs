// SPDX-License-Identifier: AGPL-3.0-or-later

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use tracing_subscriber::EnvFilter;

/// RustyTavern server. The desktop window is not built yet (UI-15), so this
/// runs the server only.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Address to listen on. Defaults to localhost only; listening on other
    /// addresses will require auth once OPS-01 lands.
    #[arg(long, default_value_t = IpAddr::V4(Ipv4Addr::LOCALHOST))]
    host: IpAddr,

    #[arg(long, default_value_t = 8800)]
    port: u16,

    /// Folder for the database, images and backups.
    #[arg(long, default_value = "data")]
    data_dir: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let store = rt_store::Store::open(&args.data_dir)
        .with_context(|| format!("could not open the database in {}", args.data_dir.display()))?;
    tracing::info!(data_dir = %store.data_dir().display(), "database ready");
    let addr = SocketAddr::new(args.host, args.port);
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| {
        format!("could not listen on {addr}; is another program using that port? Try --port")
    })?;
    tracing::info!(%addr, version = rt_core::VERSION, "RustyTavern listening");

    axum::serve(listener, rt_server::router())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .context("server stopped with an error")?;
    Ok(())
}
