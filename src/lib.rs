//! NetOps Control backend library: builds the Rocket instance used by the binary, seeder and tests.
#![allow(
    clippy::result_large_err,
    clippy::too_many_arguments,
    clippy::type_complexity
)]
pub mod auth;
pub mod config;
pub mod error;
pub mod fairings;
pub mod routes;
pub mod util;

use config::AppConfig;
use rocket::{Build, Rocket};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

pub async fn connect(database_url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(20)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(database_url)
        .await
}

pub fn build_rocket(pool: PgPool, cfg: AppConfig) -> Rocket<Build> {
    let origin = cfg.cors_allowed_origin.clone();
    let rocket = rocket::build()
        .manage(pool)
        .manage(cfg)
        .attach(fairings::RequestLogger)
        .attach(fairings::Cors {
            allowed_origin: origin,
        })
        .register("/", rocket::catchers![fairings::default_catcher]);
    routes::mount(rocket)
}
