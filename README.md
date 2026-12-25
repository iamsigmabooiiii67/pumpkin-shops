# PumpkinShops

[Download pumpkin_shops.wasm](https://github.com/iamsigmabooiiii67/pumpkin-shops/releases/latest/download/pumpkin_shops.wasm) · [Releases and checksums](https://github.com/iamsigmabooiiii67/pumpkin-shops/releases)

PumpkinShops lets players trade from a single chest or barrel on PumpkinMC 26.4.1. Stock stays in the container. Owners can log out, earn money from sales and pay customers for items. They get a summary when they return.

## Install

1. Stop Pumpkin. Download `pumpkin_shops.wasm` from a release and put it in `plugins/`. To install updates with `/update` and a restart, use the linked layout below.
2. In `pumpkin.toml`, allow the plugin to read and write its data and check GitHub for updates. For a server without an interactive console, add this table once:

   ```toml
   [plugins.overrides.PumpkinShops]
   allowed_permissions = ["fs.read.data", "fs.write.data", "http.outbound"]
   ```

3. Start Pumpkin and look for `Loaded PumpkinShops` in the log. The GitHub build is unsigned, so the server must accept unsigned WASM plugins. The target is Pumpkin `0.3.0+26.4.1-26.70`, plugin API `0.2.1`.

## Open a shop

In survival, place a single chest or barrel. Put your stock inside and close it. Hold one plain sample of the item, look at the container and run:

```text
/shop create 4 10.25 7.50
```

Each lot contains four items. Customers pay $10.25 to buy one lot or receive $7.50 to sell one lot to you. The sample stays in your hand. Use `-` for a disabled direction, for example `/shop create 4 10.25 -`.

You can also sneak and attach a regular sign to the side or top of the container. Write the following on the front, one line per field:

```text
[Shop]
4 Diamonds
Buy: $10.25
Sell: $7.50
```

Use the last chest or barrel you placed in the past five minutes, in the same session. A shop can hold one item type. Renamed, damaged or otherwise modified stacks and unrelated items stay in place. Double chests and trapped chests are unsupported.

Open your container to restock or collect incoming goods. Trading pauses while someone has the stock open. To change prices, look at your shop, use `/shop remove`, then create it again. Removal makes the container public immediately. Update or remove any old sign.

## Buy and sell

Right-click another player's shop or sign to see stock and the price per lot. Click a price in chat to trade one lot or use `/shop buy 2` for two lots. Stay near the shop. The offer expires after 60 seconds or when the shop is removed. An old chat button cannot trade at a new shop.

| Command | Action |
| --- | --- |
| `/shop` or `/pshop` | Show help. |
| `/shop info` | Inspect the shop you're looking at. |
| `/shop buy [lots]` | Buy from the last shop you inspected. Defaults to one lot. |
| `/shop sell [lots]` | Sell plain items to that shop. |
| `/shop balance` | Check your wallet. |
| `/shop list` | Show your shops and their coordinates. |
| `/shop create <items> <buy> <sell>` | Sell the item in your main hand. |
| `/shop remove` | Close your shop and leave its contents in place. |
| `/shop adopt <items> <buy> <sell>` | Admin: turn an existing unregistered container into your shop. |
| `/shop setbalance <online player or UUID> <amount>` | Admin: set a local wallet balance in dollars. |
| `/update` or `/shop update` | Server owner: check GitHub and stage a newer release. |

Trading requires survival or adventure mode. Each lot holds 1 to 64 items. Each order can cover up to 64 lots or 1,728 items, whichever is lower. Prices range from $0.01 to $1 billion per lot. The sell price cannot exceed the buy price. Players cannot trade with their own shops.

## Updates

Pumpkin gives WASM plugins write access to their own data directory. For automatic activation on the next start, put the actual WASM in `plugins/data/PumpkinShops/` and create a symbolic link to it in `plugins/`. On a fresh Linux installation, run these commands once from the server directory with Pumpkin stopped and the downloaded file in that directory:

```sh
mkdir -p plugins/data/PumpkinShops
cp pumpkin_shops.wasm plugins/data/PumpkinShops/pumpkin_shops.wasm
ln -s data/PumpkinShops/pumpkin_shops.wasm plugins/pumpkin_shops.wasm
```

Run `/update` as a level 4 operator, or `update` in the console. The plugin contacts GitHub only on request. It checks the latest stable release, compares versions, limits the download to 8 MiB and checks the WASM component header, file size and SHA-256 against GitHub's release metadata. It saves the previous linked build as `pumpkin_shops.previous` before replacing the file. Restart Pumpkin after the confirmation message. The running server stays online until you stop it.

On hosts without symbolic links, including some Android file managers, `/update` downloads the verified file to `plugins/data/PumpkinShops/pumpkin_shops.wasm`. Stop the server, copy that file over `plugins/pumpkin_shops.wasm` and start it again. Keep one copy in the top-level plugin directory.

## Configuration

The first boot creates `plugins/data/PumpkinShops/config.json`:

```json
{
  "economy": "local",
  "starting_balance_cents": 10000,
  "shops_per_player": 16,
  "low_stock_lots": 2
}
```

The default starting balance is $100.00. Local accounts use player UUIDs and persist after their first balance change. The starting balance applies to accounts without a saved balance. The plugin supports 4,096 shops and 10,000 local wallets. Owners receive an alert when a sale leaves at most `low_stock_lots` full lots.

For a shared economy, install [PVault](https://github.com/vyPal/PVault), use a currency with two fractional digits, set `"economy": "pvault"` and restart Pumpkin. PVault then controls balances, including the starting amount. Switching providers keeps the two sets of balances separate. If PVault is unavailable, payments stop until it returns.

| Permission | Default |
| --- | --- |
| `PumpkinShops:use` | Everyone |
| `PumpkinShops:create` | Everyone |
| `PumpkinShops:admin` | Operator level 3: adopt, remove other shops and set local balances |
| `PumpkinShops:update` | Operator level 4 |

## Operational notes

Back up the world, player data and `plugins/data/PumpkinShops/` together. `shops.json` holds locations and prices, `balances.json` holds local cents, and `notices.json` holds pending offline summaries. Stop the server before editing these files. An invalid file can prevent the plugin loading. Protection is active only while the plugin is running.

PumpkinShops blocks direct access by other players, hopper moves, breaking and sign edits through Pumpkin events. It filters shop blocks from explosions. Administrative world edits and plugins that bypass these events can still modify stock. Use authenticated player identities on public servers.

Trades reserve both accounts, check space and stock, then move items and transfer payment. Failed payments trigger an inventory rollback. Pumpkin saves world and player data separately from the wallet. A crash during a trade, conflicting changes from another plugin or a lost PVault reply can require manual reconciliation. Check both inventories and balances before repeating an interrupted payment.

## Build from source

Use Rust 1.100.1 with the pinned SDK in `Cargo.lock`.

```sh
rustup target add wasm32-wasip3
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --target wasm32-wasip3 -- -D warnings
cargo build --release --locked --target wasm32-wasip3
```

The release file is `target/wasm32-wasip3/release/pumpkin_shops.wasm`. Source is available under the [MIT license](LICENSE).
