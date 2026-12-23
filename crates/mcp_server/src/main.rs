mod lifecycle;
mod paths;
mod server;
mod transport;

use anyhow::Result;
use storage::{Store, StoreOptions};

use crate::{paths::database_url, server::CastleServer};

fn main() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run());
    // A client can leave Tokio's uncancellable stdin read blocked after a write failure.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    result
}

async fn run() -> Result<()> {
    let database_url = database_url(std::env::args().skip(1))?;
    paths::prepare_database_file(&database_url)?;

    let store = Store::connect(StoreOptions::new(database_url)).await?;
    lifecycle::serve(CastleServer::new(store)).await
}
