//! HTTP layer for GessoCMS. `main.rs` only parses flags and calls [`serve`].

#![forbid(unsafe_code)]

pub mod config;
pub mod editor_assets;
pub mod http;

pub use config::Config;
pub use http::{app, AppState};

/// Bind, create the data dir and database, and serve until Ctrl-C.
pub async fn serve(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    config.ensure_data_dirs()?;
    let db_url = config.database_url();
    let addr = config.addr;
    let _pool = gesso_db::connect(&db_url).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("gesso {} listening on http://{}", gesso_core::VERSION, addr);
    axum::serve(
        listener,
        app(&config).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}
