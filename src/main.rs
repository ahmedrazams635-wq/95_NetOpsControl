use netops_control::{build_rocket, config::AppConfig, connect, MIGRATOR};
use tracing_subscriber::EnvFilter;

#[rocket::main]
#[allow(clippy::result_large_err)]
async fn main() -> Result<(), rocket::Error> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let cfg = AppConfig::from_env().unwrap_or_else(|e| {
        eprintln!("configuration error: {e}");
        std::process::exit(1)
    });
    let pool = connect(&cfg.database_url).await.unwrap_or_else(|e| {
        eprintln!("database connection failed: {e}");
        std::process::exit(1)
    });
    MIGRATOR.run(&pool).await.unwrap_or_else(|e| {
        eprintln!("migration failed: {e}");
        std::process::exit(1)
    });
    tracing::info!("migrations applied; starting NetOps Control");
    let _ = build_rocket(pool, cfg).launch().await?;
    Ok(())
}
