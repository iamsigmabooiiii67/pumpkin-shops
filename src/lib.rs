mod book;
mod catalog;
mod commands;
mod economy;
mod events;
mod inventory;
mod market;
mod menu;
mod model;
mod storage;
mod update;
mod world;

use book::Book;
use economy::Economy;
use market::Notices;
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, Result, permissions, register_plugin};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

const USE: &str = "PumpkinShops:use";
const CREATE: &str = "PumpkinShops:create";
const ADMIN: &str = "PumpkinShops:admin";
const UPDATE: &str = "PumpkinShops:update";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Backend {
    Local,
    PVault,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    economy: Backend,
    starting_balance_cents: u64,
    shops_per_player: usize,
    low_stock_lots: u32,
    balance_aliases: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            economy: Backend::Local,
            starting_balance_cents: 10_000,
            shops_per_player: 16,
            low_stock_lots: 2,
            balance_aliases: true,
        }
    }
}

impl Config {
    fn load() -> Result<Self> {
        let config: Self = match storage::load("config.json")? {
            Some(config) => config,
            None => {
                let config = Self::default();
                storage::save("config.json", &config)?;
                config
            }
        };
        if config.shops_per_player > 4096 || config.low_stock_lots > 1728 {
            return Err("Invalid shop limit or low stock threshold in config.json".into());
        }
        Ok(config)
    }
}

struct State {
    book: Mutex<Book>,
    catalog: Mutex<catalog::Catalog>,
    economy: Economy,
    config: Config,
    notices: Mutex<Notices>,
}

#[derive(Clone)]
struct Shops(Arc<State>);

struct PumpkinShops;

impl Plugin for PumpkinShops {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "PumpkinShops".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec![env!("CARGO_PKG_AUTHORS").into()],
            description: env!("CARGO_PKG_DESCRIPTION").into(),
            dependencies: vec![],
            permissions: vec![
                permissions::FS_READ_DATA.into(),
                permissions::FS_WRITE_DATA.into(),
                permissions::HTTP_OUTBOUND.into(),
            ],
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        let config = Config::load()?;
        let pvault = matches!(config.economy, Backend::PVault);
        let economy = Economy::new(pvault, config.starting_balance_cents)?;
        let book = Book::load()?;
        let count = book.all().count();
        let notices = Mutex::new(storage::load(market::NOTICES)?.unwrap_or_default());
        let shops = Shops(Arc::new(State {
            book: Mutex::new(book),
            catalog: Mutex::new(catalog::load().await?),
            economy,
            config,
            notices,
        }));
        commands::register(&context, &shops).await?;
        events::register(&context, &shops);
        let provider = if pvault { "PVault" } else { "local" };
        tracing::info!("PumpkinShops: {count} shops, {provider} economy");
        Ok(())
    }
}

register_plugin!(PumpkinShops);
