//! The protocol served by the launcher itself, when the bridge cannot start: no Java runtime, or
//! a jar that could not be put in place. The plugin starts and answers `initialize` like the
//! bridge, and every `connect` and `create_database` fails with the reason, which SpelaionDB's
//! connection test shows (ADR-032, ADR-059: "named by the connection test when it is missing").

use std::sync::Arc;

use async_trait::async_trait;
use spelaion_driver_api::{ConnectParams, Connection, Driver, DriverError, Result};
use spelaion_plugin_sdk::{Plugin, run};

/// An engine of the bridge that cannot be served, and why.
struct Refused {
    engine: &'static str,
    reason: String,
}

#[async_trait]
impl Driver for Refused {
    fn engine(&self) -> &str {
        self.engine
    }

    async fn connect(&self, _params: &ConnectParams) -> Result<Box<dyn Connection>> {
        Err(DriverError::Connection(self.reason.clone()))
    }

    async fn create_database(&self, _database: &str) -> Result<()> {
        Err(DriverError::Other(self.reason.clone()))
    }
}

/// Serves the protocol until standard input closes, refusing every connection with `reason`.
pub async fn serve(reason: String) -> ! {
    let drivers: Vec<Arc<dyn Driver>> = crate::ENGINES
        .iter()
        .map(|engine| {
            Arc::new(Refused {
                engine,
                reason: reason.clone(),
            }) as Arc<dyn Driver>
        })
        .collect();
    run(Plugin::new(crate::NAME, env!("CARGO_PKG_VERSION"), drivers)).await
}
