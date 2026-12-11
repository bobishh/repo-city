//! An isolated transport relay for the native and browser room acceptance tests.
use anyhow::{Context, Result};
use iroh_relay::server::{RelayConfig, Server, ServerConfig};
use serde_json::json;
use std::{future, net::SocketAddr};

#[tokio::main]
async fn main() -> Result<()> {
    let mut config = ServerConfig::default();
    config.relay = Some(RelayConfig::new(SocketAddr::from(([127, 0, 0, 1], 0))));
    let relay = Server::spawn(config).await?;
    let address = relay.http_addr().context("relay has no HTTP address")?;
    println!("{}", json!({"relay": format!("http://{address}")}));
    future::pending::<()>().await;
    Ok(())
}
