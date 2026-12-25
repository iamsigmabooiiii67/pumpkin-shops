use crate::book::lock;
use crate::market::tell;
use crate::model::{Side, label, money, parse_offer, price};
use crate::world::{id, target};
use crate::{ADMIN, CREATE, Shops, UPDATE, USE, update};
use pumpkin_plugin_api::command::{
    Arg, ArgumentType, Command, CommandError, CommandNode, CommandSender, ConsumedArgs, StringType,
};
use pumpkin_plugin_api::commands::CommandHandler;
use pumpkin_plugin_api::common::NamedColor;
use pumpkin_plugin_api::permission::{Permission, PermissionDefault, PermissionLevel};
use pumpkin_plugin_api::{Context, ItemStack, Result, Server, TextComponent, uuid};

pub const HELP: &str = "PumpkinShops | /shop [section]  /shop search <item>\n/sellgui  /sellall [item]  /shop balance\nRight-click a player shop or use /shop info.\n/shop buy [lots]  /shop sell [lots]\nPlace a chest or barrel, hold the goods and look at it.\n/shop create <items> <buy> <sell>  (- disables a price)\n/shop list  /shop remove";

pub async fn register(context: &Context, shops: &Shops) -> Result<()> {
    for (node, description, default) in [
        (USE, "View shops and trade", PermissionDefault::Allow),
        (
            CREATE,
            "Open shops on your containers",
            PermissionDefault::Allow,
        ),
        (
            ADMIN,
            "Edit the catalog, adopt containers, remove shops and set balances",
            PermissionDefault::Op(PermissionLevel::Three),
        ),
        (
            UPDATE,
            "Install a PumpkinShops release",
            PermissionDefault::Op(PermissionLevel::Four),
        ),
    ] {
        context.register_permission(&Permission {
            node: node.into(),
            description: description.into(),
            default,
            children: vec![],
        })?;
    }
    let mut root = Command::new(
        &["shop".into(), "pshop".into()],
        "Browse and manage the marketplace",
    )
    .execute(Handler(shops.clone(), "menu"));
    for verb in [
        "help",
        "edit",
        "search",
        "section",
        "sellgui",
        "sellall",
        "balance",
        "list",
        "info",
        "remove",
        "buy",
        "sell",
        "create",
        "adopt",
        "setbalance",
        "update",
    ] {
        let handler = || Handler(shops.clone(), verb);
        let mut node = CommandNode::literal(verb).execute(handler());
        if matches!(
            verb,
            "buy" | "sell" | "create" | "adopt" | "setbalance" | "search" | "section" | "sellall"
        ) {
            node = node.then(
                CommandNode::argument("args", &ArgumentType::String(StringType::Greedy))
                    .execute(handler()),
            );
        }
        root = root.then(node);
    }
    root = root.then(
        CommandNode::argument("args", &ArgumentType::String(StringType::Greedy))
            .execute(Handler(shops.clone(), "section")),
    );
    context.register_command(root, USE.into()).await;
    let sell = Command::new(&["sellgui".into()], "Choose items to sell")
        .execute(Handler(shops.clone(), "sellgui"));
    context.register_command(sell, USE.into()).await;
    let sell_all = Command::new(&["sellall".into()], "Review everything you can sell")
        .execute(Handler(shops.clone(), "sellall"))
        .then(
            CommandNode::argument("args", &ArgumentType::String(StringType::Greedy))
                .execute(Handler(shops.clone(), "sellall")),
        );
    context.register_command(sell_all, USE.into()).await;
    let editor = Command::new(&["editshop".into()], "Edit the server shop")
        .execute(Handler(shops.clone(), "edit"));
    context.register_command(editor, ADMIN.into()).await;
    if !shops.0.economy.is_pvault() && shops.0.config.balance_aliases {
        let balance = Command::new(
            &["balance".into(), "bal".into(), "money".into()],
            "View your shop balance",
        )
        .execute(Handler(shops.clone(), "balance"));
        context.register_command(balance, USE.into()).await;
    }
    let updater = Command::new(&["update".into()], "Update PumpkinShops from GitHub")
        .execute(Handler(shops.clone(), "update"));
    context.register_command(updater, UPDATE.into()).await;
    Ok(())
}

struct Handler(Shops, &'static str);

impl CommandHandler for Handler {
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        let text = match args.get_value("args") {
            Arg::Simple(s) | Arg::Msg(s) => s,
            _ => return Err(CommandError::InvalidConsumption(None)),
        };
        self.0
            .run(&server, &sender, self.1, &text)
            .await
            .map(|_| 1)
            .map_err(|e| {
                CommandError::CommandFailed(TextComponent::text(&e).color_named(NamedColor::Red))
            })
    }
}

impl Shops {
    async fn run(
        &self,
        server: &Server,
        sender: &CommandSender,
        verb: &str,
        text: &str,
    ) -> Result<()> {
        if verb == "update" {
            if !sender.is_console() && !sender.has_permission(UPDATE.into()).await {
                return Err("Only a server owner can update PumpkinShops.".into());
            }
            return update::start(sender);
        }
        if !sender.is_console() && !sender.has_permission(USE.into()).await {
            return Err("You can't use shops.".into());
        }
        if verb == "help" || (verb == "menu" && sender.is_console()) {
            sender.send_message(TextComponent::text(HELP).color_named(NamedColor::Gold));
            return Ok(());
        }
        if text.len() > 128 {
            return Err("Shop command too long.".into());
        }
        let args: Vec<_> = text.split_whitespace().collect();
        let admin = matches!(verb, "remove" | "adopt" | "setbalance")
            && (sender.is_console() || sender.has_permission(ADMIN.into()).await);
        if matches!(verb, "adopt" | "setbalance") && !admin {
            return Err("Only an admin can do that.".into());
        }
        if verb == "setbalance" {
            let [name, amount] = args.as_slice() else {
                return Err("Use /shop setbalance <online player or UUID> <amount>".into());
            };
            let account = server
                .get_player_by_name(name)
                .map(|p| id(&p))
                .or_else(|| uuid::parse(name).map(uuid::to_string))
                .ok_or("Use an online player name or UUID.")?;
            let cents = match *amount {
                "0" | "0.00" => 0,
                _ => price(amount)?,
            };
            if lock(&self.0.book).busy(&account) {
                return Err("A trade is in progress.".into());
            }
            self.0.economy.set_balance(&account, cents)?;
            sender.send_message(TextComponent::text(&format!(
                "Set {name}'s shop balance to {}.",
                money(cents)
            )));
            return Ok(());
        }
        let player = sender.as_player().ok_or("Use this command in-game.")?;
        let account = id(&player);
        match verb {
            "menu" => return self.open_menu(&player).await,
            "edit" => return self.open_editor(&player).await,
            "section" => return self.open_section(&player, text).await,
            "search" => return self.search_menu(&player, text.trim()).await,
            "sellgui" | "sellall" => return self.sell_menu(&player, verb == "sellall", text).await,
            "balance" => {
                let balance = self.0.economy.balance(&account).await?;
                let currency = if self.0.economy.is_pvault() {
                    "PVault"
                } else {
                    "Shop"
                };
                tell(
                    &player,
                    &format!("{currency} balance: {}", money(balance)),
                    NamedColor::Gold,
                );
            }
            "create" | "adopt" => {
                let [lot, buy, sell] = args.as_slice() else {
                    return Err(format!(
                        "Use /shop {verb} <items> <buy> <sell>. Example: /shop {verb} 4 10 7"
                    ));
                };
                let chest = target(&player)?;
                let held = player
                    .get_inventory()
                    .get_main_hand()
                    .ok_or("Hold a sample of the item in your main hand.")?;
                let key = held.get_registry_key().await;
                let offer = parse_offer(&key, lot, buy, sell)?;
                if !held.is_similar(ItemStack::new(&offer.item, 1)).await {
                    return Err("Use a plain, unmodified item as your sample.".into());
                }
                self.create(&player, chest, None, offer, verb == "adopt")
                    .await?;
            }
            "info" | "remove" => {
                let pos = target(&player)?;
                let shop = lock(&self.0.book)
                    .find(&pos)
                    .cloned()
                    .ok_or("Look at a registered shop.")?;
                if verb == "info" {
                    return self.inspect(&player, &shop).await;
                }
                lock(&self.0.book).remove(&shop, &account, admin)?;
                tell(
                    &player,
                    "Shop removed. The container is public again. Remove or edit any old sign.",
                    NamedColor::Yellow,
                );
            }
            "list" => {
                let mut owned: Vec<_> = lock(&self.0.book)
                    .all()
                    .filter(|shop| shop.owner == account)
                    .map(|shop| {
                        format!(
                            "{} | {} ({})",
                            label(&shop.item),
                            shop.chest.coords(),
                            shop.chest.world
                        )
                    })
                    .collect();
                owned.sort();
                tell(
                    &player,
                    &format!("Your shops: {}", owned.len()),
                    NamedColor::Gold,
                );
                for line in owned.iter().take(32) {
                    tell(&player, line, NamedColor::White);
                }
            }
            "buy" | "sell" => {
                let side = if verb == "buy" { Side::Buy } else { Side::Sell };
                let lots = args
                    .first()
                    .unwrap_or(&"1")
                    .parse()
                    .map_err(|_| "Enter a whole number of lots.")?;
                let token = args
                    .get(1)
                    .map(|s| s.parse())
                    .transpose()
                    .map_err(|_| "Inspect the shop again.")?;
                if args.len() > 2 {
                    return Err(format!("Use /shop {verb} [lots]"));
                }
                self.trade(server, &player, side, lots, token).await?;
            }
            _ => return Err(HELP.into()),
        }
        Ok(())
    }
}
