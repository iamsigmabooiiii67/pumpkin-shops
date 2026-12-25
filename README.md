# PumpkinShops

[Download pumpkin_shops.wasm](https://github.com/iamsigmabooiiii67/pumpkin-shops/releases/latest/download/pumpkin_shops.wasm) · [Releases and checksums](https://github.com/iamsigmabooiiii67/pumpkin-shops/releases)

PumpkinShops is an MIT-licensed Rust/WASM plugin for PumpkinMC 26.4.1. Type `/shop` to browse the server catalog, sell items in your inventory or find player shops nearby. Admins can edit the catalog in-game with `/shop edit`.

![The main shop and the first page of Blocks in Minecraft Java 26.4.1](docs/shop.png)

[Item prices and click controls](docs/prices.png) · [Stack checkout and section editor](docs/checkout-editor.png) · [Sell multiple items](docs/sell.png)

Server listings have unlimited stock and use the server economy. Player shops use the owner's actual chest or barrel and wallet. Owners can log out, earn money from sales and pay customers for items. They get a summary when they return.

## Install

1. Stop Pumpkin. Download `pumpkin_shops.wasm` from a release and put it in `plugins/`. To install updates with `/update` and a restart, use the linked layout below.
2. In `pumpkin.toml`, allow the plugin to read and write its data and check GitHub for updates. For a server without an interactive console, add this table once:

   ```toml
   [plugins.overrides.PumpkinShops]
   allowed_permissions = ["fs.read.data", "fs.write.data", "http.outbound"]
   ```

3. Start Pumpkin and look for `Loaded PumpkinShops` in the log. The GitHub build is unsigned, so the server must accept unsigned WASM plugins. The target is Pumpkin `0.3.0+26.4.1-26.70`, plugin API `0.2.1`.

## Browse the shop

Open `/shop` and choose a section, or go directly to `/shop blocks`. Fresh installs have 240 listings across 15 sections. Hover over the gold ingot for your balance. Use the compass to search, the hopper to sell inventory items and the chest to browse player shops in your world. The arrows change pages. The nether star takes you back to the main menu.

| Left to right | First | Second | Third | Fourth | Fifth |
| --- | --- | --- | --- | --- | --- |
| Top row | Blocks | Wood | Colors | Decorations | Redstone |
| Middle row | Farming | Food | Mob Drops | Minerals | Fishing |
| Bottom row | Tools | Gear | Brewing | Nether | End |

Hover over a product to see the buy and sell prices per item. The available actions depend on which prices the admin has enabled.

| Click | Action |
| --- | --- |
| Left | Choose how many to buy. |
| Right | Choose how many to sell. |
| Shift + left | Pick whole stacks to buy. Each item uses its own stack size. |
| Shift + right | Review a sale of every plain copy of that item in your inventory. |

At checkout, use the red and green panes to change the quantity by 1, 16 or 32. The outer buttons reset to one or select the maximum. Purchases respect your balance and available inventory space. The chest opens stack options and the sunflower switches between buying and selling. The middle icon shows up to 64 items. Read the title or hover over that item for the full quantity and total.

Click the green glass on the bottom row to confirm. A barrier there explains why an order is unavailable. The red glass cancels. Both successful server trades and cancellations take you back to the page you came from. Esc closes the menu.

Use `/shop search oak` to search item IDs, display names and section names. The compass takes the next chat message as a search within 45 seconds. Type `cancel` to return. Player shops show prices and coordinates, nearest first. Move within seven blocks to trade.

## Sell from your inventory

`/sellgui` shows what the server buys from your inventory. Left-click an item in the menu or your inventory to select or deselect all plain copies of that type. Selected icons glint. Right-click to review a separate sale of just that type in a smaller quantity. The hopper selects everything, the sponge clears the selection, and the title shows the current payout. Click the green glass to sell the selected types in one transaction.

`/sellall` starts with all eligible items selected. `/sellall wheat` reviews only wheat. Both wait for confirmation. Renamed, enchanted, damaged and other modified stacks stay in your inventory.

## Edit the server catalog

Open `/shop edit`, `/editshop` or the comparator on `/shop`. Admins can also right-click a section on the main menu or click the comparator on a product page. All entry points require `PumpkinShops:admin` (operator level 3 by default). The plugin checks permission on each action and text submission.

1. Choose a section or click a light gray pane to create one in that exact slot. Pick a plain item from your inventory, or use the name tag to type an item ID such as `cherry_sapling`. You keep the sample.
2. The name tag edits the title, the book changes a description and the painting picks a frame color or removes the border. In a section, click the top center icon to replace it. Use the dye to hide or show the section. The eye previews it as a customer.
3. Click an empty pane in a section to add a product there. Select an item the same way you chose the section icon. If the item already exists, you can edit the original listing or move it here with its prices intact.
4. In the item editor, the gold ingot sets what players pay and the emerald sets what they receive. Use the keypad for exact prices. The gold nugget adds a decimal point, the shears erase one digit and the sponge clears the entry. Use green glass to accept a price or the barrier to disable that direction.
5. Set an optional display name and description. These change the menu only. Click **Save listing** to publish your edits. Closing the item editor discards the draft.

Right-click a section or listing in the editor, then click its new slot. Occupied slots swap places. Use the arrows to move products between pages. The chest in the item editor moves a listing to the first free slot in another section. The gold block previews a 10% or 25% increase or decrease across the section, including other pages. Prices round to cents with a one-cent minimum. TNT asks for confirmation before deleting a listing or an entire section.

Text prompts take your next chat message within 45 seconds. Type `cancel` to go back or `-` to clear an optional label or description. Limits: 24 characters for the main title, 20 for a section name, 32 for an item name and 48 for a description.

The main menu holds 21 sections. Each section has 10 editor pages of 21 slots. Each vanilla item can appear once in the catalog. Players skip blank pages and cannot see hidden or empty sections. Hide every section to run a player-only market. Changes take effect immediately. Reopen old menus to see updated prices.

### Upgrading from 0.2.0

Back up `plugins/data/PumpkinShops/` before upgrading. Existing shops, prices and balances stay in place. The plugin assigns grid positions to older entries in memory. Once you save catalog edits, the file includes new fields that 0.2.0 can't read.

To add missing starter sections, click the bookshelf in `/shop edit`, check the preview, then confirm. It skips existing section names and items already sold anywhere in the catalog, including hidden sections. Check the [starter prices](catalog.json) against your economy before opening the shop to players.

## Open a player shop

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

## Player trades and commands

Right-click another player's shop or sign to open checkout. Quantities are in whole lots. The center item shows the number of items, stock and prices. For chat controls, look at the shop and use `/shop info`. Click a price to trade one lot or use `/shop buy 2` for two lots. Stay near the shop. The offer expires after 60 seconds or when the shop is removed. An old chat button cannot trade at a new shop.

| Command | Action |
| --- | --- |
| `/shop` or `/pshop` | Open the marketplace. |
| `/shop <section>` or `/shop section <section>` | Go to a section, for example `/shop mob_drops`. Use the second form if a name overlaps a command. |
| `/shop search [query]` | Find server listings. |
| `/sellgui` or `/shop sellgui` | Choose items to sell. |
| `/sellall [item]` or `/shop sellall [item]` | Review a sale of all eligible items or one item type. |
| `/shop edit` or `/editshop` | Admin: edit the server catalog and layout. |
| `/shop help` | Show player shop commands. |
| `/shop info` | Inspect the shop you're looking at in chat. |
| `/shop buy [lots]` | Buy from the last shop you inspected. Defaults to one lot. |
| `/shop sell [lots]` | Sell plain items to that shop. |
| `/shop balance` | Check your wallet. Local aliases: `/balance`, `/bal`, `/money`. |
| `/shop list` | Show your shops and their coordinates. |
| `/shop create <items> <buy> <sell>` | Sell the item in your main hand. |
| `/shop remove` | Close your shop and leave its contents in place. |
| `/shop adopt <items> <buy> <sell>` | Admin: turn an existing unregistered container into your shop. |
| `/shop setbalance <online player or UUID> <amount>` | Admin: set a local wallet balance in dollars. |
| `/update` or `/shop update` | Server owner: check GitHub and stage a newer release. |

Trading requires survival or adventure mode. Each player shop lot holds 1 to 64 items. Each player shop order can cover up to 64 lots or 1,728 items, whichever is lower. Prices range from $0.01 to $1 billion per lot or server item. The sell price cannot exceed the buy price. Players cannot trade with their own shops.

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
  "low_stock_lots": 2,
  "balance_aliases": true
}
```

The default starting balance is $100.00. Local accounts use player UUIDs and persist after their first balance change. The starting balance applies to accounts without a saved balance. Set `balance_aliases` to `false` if another plugin already provides `/balance`, `/bal` or `/money`. The plugin supports 4,096 shops and 10,000 local wallets. Owners receive an alert when a sale leaves at most `low_stock_lots` full lots.

For a shared economy, install [PVault](https://github.com/vyPal/PVault), use a currency with two fractional digits, set `"economy": "pvault"` and restart Pumpkin. PVault then controls balances, including the starting amount. Switching providers keeps the two sets of balances separate. If PVault is unavailable, payments stop until it returns.

| Permission | Default |
| --- | --- |
| `PumpkinShops:use` | Everyone |
| `PumpkinShops:create` | Everyone |
| `PumpkinShops:admin` | Operator level 3: edit the catalog, adopt containers, remove other shops and set local balances |
| `PumpkinShops:update` | Operator level 4 |

## Operational notes

Back up the world, player data and `plugins/data/PumpkinShops/` together. `shops.json` holds player shop locations and prices, `balances.json` holds local cents, and `notices.json` holds pending offline summaries. `layout.json` saves the main title and frame when customized. `catalog.json` stores sections, products and their positions. Stop Pumpkin before manually editing these files. An invalid file can prevent the plugin loading. Protection is active only while the plugin is running.

The plugin copies the [default catalog](catalog.json) on first start. Each `buy_cents` or `sell_cents` value is an integer in cents. Omit a price or set it to `null` to disable it. A `slot` is a zero-based position in the seven-column interior grid. Section slots run from 0 to 20. Product slots run from 0 to 209, with page two starting at 21. Themes: `slate`, `forest`, `ocean`, `amber`, `cherry`, `amethyst`, `clear`.

PumpkinShops blocks direct access by other players, hopper moves, breaking and sign edits through Pumpkin events. It filters shop blocks from explosions. Administrative world edits and plugins that bypass these events can still modify stock. Use authenticated player identities on public servers.

Trades reserve the accounts involved, check space and stock, then move items and settle payment. Failed payments trigger an inventory rollback. Pumpkin saves world and player data separately from the wallet. A crash during a trade, conflicting changes from another plugin or a lost PVault reply can require manual reconciliation. Check both inventories and balances before repeating an interrupted payment.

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
