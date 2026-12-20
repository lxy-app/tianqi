use std::error::Error;

use tianqi_gateway::{app, config::AppConfig, telemetry};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let config = AppConfig::load()?;
    telemetry::init(config.log_filter(), config.log_format())?;
    app::run(&config).await?;
    Ok(())
}
