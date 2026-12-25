use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Deserializer, Serialize, de};

use crate::storage;

const FILE: &str = "balances.json";
const MAX_ACCOUNTS: usize = 10_000;
const FULL: &str = "The standalone wallet has reached its account limit.";

pub struct Economy {
    local: Option<Mutex<Wallet>>,
}

impl Economy {
    /// PVault is checked on each operation so a provider failure never opens a local wallet.
    pub fn new(pvault: bool, starting_cents: u64) -> Result<Self, String> {
        if pvault {
            return Ok(Self { local: None });
        }
        let wallet = Wallet {
            starting_cents,
            balances: storage::load(FILE)?.unwrap_or_default(),
            save: |balances| storage::save(FILE, balances),
        };
        Ok(Self {
            local: Some(Mutex::new(wallet)),
        })
    }

    pub fn is_pvault(&self) -> bool {
        self.local.is_none()
    }

    fn wallet(&self) -> Result<MutexGuard<'_, Wallet>, String> {
        self.local
            .as_ref()
            .ok_or("Use PVault to set balances.")?
            .lock()
            .map_err(|_| "The standalone wallet is unavailable.".into())
    }

    pub async fn balance(&self, id: &str) -> Result<u64, String> {
        let player = player_id(id)?;
        if self.is_pvault() {
            return pvault::balance(player).await;
        }
        Ok(self.wallet()?.balance(id))
    }

    pub async fn transfer(&self, from: &str, to: &str, cents: u64) -> Result<(), String> {
        let payer = player_id(from)?;
        let recipient = player_id(to)?;
        if payer == recipient {
            return Err("You cannot pay yourself.".into());
        }
        if cents == 0 {
            return Err("Payment must be positive.".into());
        }
        if self.is_pvault() {
            return pvault::transfer(payer, recipient, cents).await;
        }

        let mut wallet = self.wallet()?;
        let debit = wallet
            .balance(from)
            .checked_sub(cents)
            .ok_or("Insufficient funds.")?;
        let credit = wallet
            .balance(to)
            .checked_add(cents)
            .ok_or("Recipient balance would overflow.")?;
        wallet.commit([(from, debit), (to, credit)])
    }

    pub async fn adjust(&self, id: &str, delta: i64) -> Result<(), String> {
        let player = player_id(id)?;
        if delta == 0 {
            return Err("Payment must be nonzero.".into());
        }
        if self.is_pvault() {
            return pvault::adjust(player, delta).await;
        }
        let mut wallet = self.wallet()?;
        let updated = wallet
            .balance(id)
            .checked_add_signed(delta)
            .ok_or(if delta < 0 {
                "Insufficient funds."
            } else {
                "Balance limit reached."
            })?;
        wallet.commit([(id, updated)])
    }

    pub fn set_balance(&self, id: &str, cents: u64) -> Result<(), String> {
        player_id(id)?;
        self.wallet()?.commit([(id, cents)])
    }
}

fn player_id(id: &str) -> Result<[u8; 16], String> {
    const INVALID: &str = "Invalid player UUID.";
    if id.len() != 36 {
        return Err(INVALID.into());
    }
    let mut uuid = 0u128;
    for (i, byte) in id.bytes().enumerate() {
        let digit = match (i, byte) {
            (8 | 13 | 18 | 23, b'-') => continue,
            (8 | 13 | 18 | 23, _) => return Err(INVALID.into()),
            (_, b'0'..=b'9') => byte - b'0',
            (_, b'a'..=b'f') => byte - b'a' + 10,
            _ => return Err(INVALID.into()),
        };
        uuid = (uuid << 4) | u128::from(digit);
    }
    Ok(uuid.to_be_bytes())
}

#[derive(Default, Serialize)]
struct Balances(BTreeMap<String, u64>);

impl<'de> Deserialize<'de> for Balances {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Balances;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map from player UUIDs to unsigned cents")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Balances, A::Error> {
                let mut balances = BTreeMap::new();
                while let Some((id, cents)) = map.next_entry::<String, u64>()? {
                    if balances.len() == MAX_ACCOUNTS {
                        return Err(de::Error::custom(FULL));
                    }
                    player_id(&id).map_err(de::Error::custom)?;
                    if balances.insert(id, cents).is_some() {
                        return Err(de::Error::custom("Duplicate wallet UUID."));
                    }
                }
                Ok(Balances(balances))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

struct Wallet {
    starting_cents: u64,
    balances: Balances,
    save: fn(&Balances) -> Result<(), String>,
}

impl Wallet {
    fn balance(&self, id: &str) -> u64 {
        self.balances
            .0
            .get(id)
            .copied()
            .unwrap_or(self.starting_cents)
    }

    fn commit<const N: usize>(&mut self, changes: [(&str, u64); N]) -> Result<(), String> {
        let balances = &mut self.balances.0;
        let new = changes
            .iter()
            .filter(|(id, _)| !balances.contains_key(*id))
            .count();
        if balances.len() + new > MAX_ACCOUNTS {
            return Err(FULL.into());
        }

        // Keep only the touched entries for rollback. An absent account and a zero balance differ.
        let previous = changes.map(|(id, cents)| (id, balances.insert(id.to_owned(), cents)));
        if let Err(err) = (self.save)(&self.balances) {
            for (id, old) in previous {
                match old {
                    Some(cents) => self.balances.0.insert(id.to_owned(), cents),
                    None => self.balances.0.remove(id),
                };
            }
            return Err(err);
        }
        Ok(())
    }
}

// Subset of https://github.com/vyPal/PVault/blob/master/proto/pvault/economy/v1/economy.proto
mod pvault {
    use prost::{Message, Oneof};
    use pumpkin_plugin_api::ipc;

    const VERSION: Version = Version {
        major: 1,
        minor: 1,
        patch: 0,
    };
    const MAX_REPLY: usize = 16 * 1024;
    const INVALID: &str = "Invalid PVault response.";

    #[derive(Message)]
    struct Version {
        #[prost(uint32, tag = "1")]
        major: u32,
        #[prost(uint32, tag = "2")]
        minor: u32,
        #[prost(uint32, tag = "3")]
        patch: u32,
    }

    #[derive(Message)]
    struct AccountId {
        #[prost(oneof = "Account", tags = "1, 2")]
        kind: Option<Account>,
    }

    #[derive(Oneof)]
    enum Account {
        #[prost(bytes, tag = "1")]
        Player(Vec<u8>),
        #[prost(string, tag = "2")]
        Named(String),
    }

    fn player_account(player: [u8; 16]) -> AccountId {
        AccountId {
            kind: Some(Account::Player(player.to_vec())),
        }
    }

    #[derive(Message)]
    struct Request {
        #[prost(message, tag = "1")]
        version: Option<Version>,
        #[prost(oneof = "Query", tags = "16, 17, 19, 20, 21")]
        body: Option<Query>,
    }

    #[derive(Oneof)]
    enum Query {
        #[prost(message, tag = "16")]
        GetCurrency(()),
        #[prost(message, tag = "17")]
        GetBalance(GetBalance),
        #[prost(message, tag = "19")]
        Deposit(Adjustment),
        #[prost(message, tag = "20")]
        Withdraw(Adjustment),
        #[prost(message, tag = "21")]
        Transfer(Transfer),
    }

    #[derive(Message)]
    struct GetBalance {
        #[prost(message, tag = "1")]
        account: Option<AccountId>,
    }

    #[derive(Message)]
    struct Adjustment {
        #[prost(message, tag = "1")]
        account: Option<AccountId>,
        #[prost(int64, tag = "2")]
        amount: i64,
        #[prost(string, tag = "3")]
        reason: String,
    }

    #[derive(Message)]
    struct Transfer {
        #[prost(message, tag = "1")]
        from: Option<AccountId>,
        #[prost(message, tag = "2")]
        to: Option<AccountId>,
        #[prost(int64, tag = "3")]
        amount: i64,
        #[prost(string, tag = "4")]
        reason: String,
    }

    #[derive(Message)]
    struct Response {
        #[prost(message, tag = "1")]
        version: Option<Version>,
        #[prost(oneof = "Reply", tags = "2, 16, 17, 21")]
        body: Option<Reply>,
    }

    #[derive(Oneof)]
    enum Reply {
        #[prost(message, tag = "2")]
        Error(Error),
        #[prost(message, tag = "16")]
        Currency(CurrencyInfo),
        #[prost(message, tag = "17")]
        Balance(Balance),
        #[prost(message, tag = "21")]
        Transfer(TransferResult),
    }

    #[derive(Message)]
    struct Error {
        #[prost(int32, tag = "1")]
        code: i32,
        #[prost(string, tag = "2")]
        message: String,
    }

    #[derive(Message)]
    struct CurrencyInfo {
        #[prost(uint32, tag = "4")]
        fraction_digits: u32,
        #[prost(int64, tag = "5")]
        starting_balance: i64,
    }

    #[derive(Message)]
    struct Balance {
        #[prost(message, tag = "1")]
        account: Option<AccountId>,
        #[prost(int64, tag = "2")]
        amount: i64,
        #[prost(int64, tag = "3")]
        previous: i64,
    }

    #[derive(Message)]
    struct TransferResult {
        #[prost(message, tag = "1")]
        from: Option<Balance>,
        #[prost(message, tag = "2")]
        to: Option<Balance>,
    }

    impl Balance {
        fn check(self, player: [u8; 16], delta: i64) -> Result<u64, String> {
            let Some(Account::Player(id)) = self.account.and_then(|account| account.kind) else {
                return Err(INVALID.into());
            };
            if id != player
                || self.previous < 0
                || self.previous.checked_add(delta) != Some(self.amount)
            {
                return Err(INVALID.into());
            }
            u64::try_from(self.amount).map_err(|_| INVALID.into())
        }
    }

    fn decode(bytes: &[u8]) -> Result<Reply, String> {
        if bytes.len() > MAX_REPLY {
            return Err(INVALID.into());
        }
        let response = Response::decode(bytes).map_err(|_| INVALID)?;
        if response.version.ok_or(INVALID)?.major != VERSION.major {
            return Err("Incompatible PVault version. Expected v1.".into());
        }
        match response.body.ok_or(INVALID)? {
            Reply::Error(err) => Err(format!("PVault ({}): {:.200}", err.code, err.message)),
            Reply::Currency(info) if info.fraction_digits != 2 => {
                Err("PVault must use two fractional digits.".into())
            }
            Reply::Currency(info) if info.starting_balance < 0 => Err(INVALID.into()),
            reply => Ok(reply),
        }
    }

    async fn send(query: Query) -> Result<Reply, String> {
        let request = Request {
            version: Some(VERSION),
            body: Some(query),
        };
        let reply = ipc::send_ipc_message("PVault".into(), request.encode_to_vec())
            .await
            .map_err(|_| "PVault is unavailable.")?
            .map_err(|err| format!("PVault rejected the request: {err:.200}"))?;
        decode(&reply)
    }

    async fn request(query: Query) -> Result<Reply, String> {
        let Reply::Currency(_) = send(Query::GetCurrency(())).await? else {
            return Err(INVALID.into());
        };
        send(query).await
    }

    pub(super) async fn balance(player: [u8; 16]) -> Result<u64, String> {
        let query = GetBalance {
            account: Some(player_account(player)),
        };
        let Reply::Balance(balance) = request(Query::GetBalance(query)).await? else {
            return Err(INVALID.into());
        };
        balance.check(player, 0)
    }

    pub(super) async fn adjust(player: [u8; 16], delta: i64) -> Result<(), String> {
        let adjustment = Adjustment {
            account: Some(player_account(player)),
            amount: delta
                .checked_abs()
                .ok_or("Payment exceeds the PVault limit.")?,
            reason: "Server shop trade".into(),
        };
        let query = if delta > 0 {
            Query::Deposit(adjustment)
        } else {
            Query::Withdraw(adjustment)
        };
        let Reply::Balance(balance) = request(query).await? else {
            return Err(INVALID.into());
        };
        balance.check(player, delta)?;
        Ok(())
    }

    pub(super) async fn transfer(from: [u8; 16], to: [u8; 16], cents: u64) -> Result<(), String> {
        let amount = i64::try_from(cents).map_err(|_| "Payment exceeds the PVault limit.")?;
        let query = Transfer {
            from: Some(player_account(from)),
            to: Some(player_account(to)),
            amount,
            reason: "Chest shop trade".into(),
        };
        // PVault v1 has no idempotency key. Never resend an unacknowledged payment.
        let Reply::Transfer(result) = request(Query::Transfer(query)).await? else {
            return Err(INVALID.into());
        };
        result.from.ok_or(INVALID)?.check(from, -amount)?;
        result.to.ok_or(INVALID)?.check(to, amount)?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn requires_a_versioned_two_digit_currency() {
            // v1.7.2 CurrencyInfo with fraction_digits = 2. Minor/patch are advisory.
            let mut reply = [10, 6, 8, 1, 16, 7, 24, 2, 130, 1, 2, 32, 2];
            assert!(matches!(decode(&reply), Ok(Reply::Currency(_))));
            assert!(decode(&reply[8..]).is_err());
            assert!(decode(&reply[..12]).is_err());
            reply[3] = 2;
            assert!(decode(&reply).is_err());
            reply[3] = 1;
            reply[12] = 3;
            assert!(decode(&reply).is_err());
        }

        #[test]
        fn checks_player_identity_and_exact_signed_changes() -> Result<(), String> {
            let id = super::super::player_id("00112233-4455-6677-8899-aabbccddeeff")?;
            let receipt = |previous, amount| Balance {
                account: Some(player_account(
                    0x00112233445566778899aabbccddeeff_u128.to_be_bytes(),
                )),
                amount,
                previous,
            };
            assert_eq!(receipt(500, 0).check(id, -500), Ok(0));
            assert_eq!(receipt(20, 520).check(id, 500), Ok(520));
            assert!(receipt(20, 520).check([0; 16], 500).is_err());
            assert!(receipt(20, 519).check(id, 500).is_err());
            assert!(receipt(499, -1).check(id, -500).is_err());
            assert!(receipt(i64::MAX, 0).check(id, 1).is_err());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Poll::Ready, Waker};

    const BUYER: &str = "00112233-4455-6677-8899-aabbccddeeff";
    const OWNER: &str = "10000000-0000-0000-0000-000000000001";

    fn poll<T>(future: impl Future<Output = T>) -> Poll<T> {
        std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop()))
    }

    fn local(save: fn(&Balances) -> Result<(), String>) -> Economy {
        Economy {
            local: Some(Mutex::new(Wallet {
                starting_cents: 125,
                balances: Balances::default(),
                save,
            })),
        }
    }

    #[test]
    fn saves_both_players_together_and_keeps_zero_after_spending_every_cent() {
        let economy = local(|balances| {
            let saved = serde_json::to_value(balances).map_err(|e| e.to_string())?;
            assert_eq!(saved, serde_json::json!({(BUYER): 0, (OWNER): 250}));
            Ok(())
        });
        assert_eq!(poll(economy.balance(BUYER)), Ready(Ok(125)));
        assert_eq!(poll(economy.transfer(BUYER, OWNER, 125)), Ready(Ok(())));
        assert!(matches!(
            poll(economy.transfer(BUYER, OWNER, 1)),
            Ready(Err(_))
        ));
        assert_eq!(poll(economy.balance(BUYER)), Ready(Ok(0)));
        assert_eq!(poll(economy.balance(OWNER)), Ready(Ok(250)));
    }

    #[test]
    fn server_trades_never_overdraw_and_revert_failed_credits() {
        let economy = local(|balances| {
            if balances.0.get(BUYER) == Some(&124) {
                Err("save failed".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(poll(economy.adjust(BUYER, -125)), Ready(Ok(())));
        assert!(matches!(poll(economy.adjust(BUYER, -1)), Ready(Err(_))));
        assert_eq!(
            poll(economy.adjust(BUYER, 124)),
            Ready(Err("save failed".into()))
        );
        assert_eq!(poll(economy.balance(BUYER)), Ready(Ok(0)));
        assert_eq!(poll(economy.adjust(BUYER, 125)), Ready(Ok(())));
        assert_eq!(poll(economy.balance(BUYER)), Ready(Ok(125)));
    }

    #[test]
    fn failed_save_restores_the_payer_and_removes_the_new_account() -> Result<(), String> {
        let economy = local(|balances| {
            if balances.0.get(BUYER) == Some(&70) {
                Ok(())
            } else {
                Err("disk full".into())
            }
        });
        economy.set_balance(BUYER, 70)?;
        assert_eq!(
            poll(economy.transfer(BUYER, OWNER, 20)),
            Ready(Err("disk full".into()))
        );
        assert!(economy.set_balance(BUYER, 0).is_err());
        assert_eq!(poll(economy.balance(BUYER)), Ready(Ok(70)));
        assert!(!economy.wallet()?.balances.0.contains_key(OWNER));
        Ok(())
    }

    #[test]
    fn rejects_self_zero_and_overflow_without_a_debit() -> Result<(), String> {
        let economy = local(|_| Ok(()));
        economy.set_balance(OWNER, u64::MAX)?;
        for (to, cents) in [(BUYER, 1), (OWNER, 0), (OWNER, 1)] {
            assert!(matches!(
                poll(economy.transfer(BUYER, to, cents)),
                Ready(Err(_))
            ));
        }
        assert_eq!(poll(economy.balance(BUYER)), Ready(Ok(125)));
        assert_eq!(poll(economy.balance(OWNER)), Ready(Ok(u64::MAX)));
        let pvault = Economy::new(true, 0)?;
        assert!(pvault.set_balance(BUYER, 1).is_err());
        assert!(matches!(
            poll(pvault.transfer(BUYER, OWNER, u64::MAX)),
            Ready(Err(_))
        ));
        Ok(())
    }

    #[test]
    fn rejects_duplicate_aliased_and_negative_saved_balances() {
        for json in [
            format!(r#"{{"{BUYER}":1,"{BUYER}":2}}"#),
            format!(r#"{{"{}":1}}"#, BUYER.to_uppercase()),
            format!(r#"{{"{}":1}}"#, BUYER.replace('-', "")),
            format!(r#"{{"{BUYER}":-1}}"#),
        ] {
            assert!(serde_json::from_str::<Balances>(&json).is_err());
        }
    }
}
