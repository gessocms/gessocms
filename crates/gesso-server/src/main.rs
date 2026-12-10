use clap::Parser;

/// gesso: fast, open-source visual CMS.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Address to listen on.
    #[arg(long, env = "GESSO_ADDR", default_value = "127.0.0.1:4848")]
    addr: std::net::SocketAddr,
    /// Database URL. SQLite file by default.
    #[arg(long, env = "GESSO_DATABASE_URL", default_value = "sqlite://gesso.db")]
    database_url: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    gesso_server::serve(args.addr, &args.database_url).await
}
