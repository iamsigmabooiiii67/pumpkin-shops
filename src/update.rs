use crate::market::tell;
use pumpkin_plugin_api::{
    Result, TextComponent, command::CommandSender, common::NamedColor, scheduler,
};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/iamsigmabooiiii67/pumpkin-shops/releases/latest";
const ASSET: &str = "pumpkin_shops.wasm";
const MAX_WASM: usize = 8 * 1024 * 1024;
const WASM_COMPONENT: &[u8] = b"\0asm\r\0\x01\0";
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn start(sender: &CommandSender) -> Result<()> {
    if RUNNING.swap(true, Ordering::AcqRel) {
        return Err("An update check is already running.".into());
    }
    let recipient = sender.as_player().map(|p| p.get_id());
    sender.send_message(TextComponent::text(&format!(
        "PumpkinShops {CURRENT}: checking GitHub Releases..."
    )));
    scheduler::schedule_delayed_task(1, move |server| async move {
        let result = update().await;
        RUNNING.store(false, Ordering::Release);
        let (msg, color) = match result {
            Ok(msg) => {
                tracing::info!("{msg}");
                (msg, NamedColor::Green)
            }
            Err(e) => {
                let msg = format!("PumpkinShops update failed: {e}");
                tracing::warn!("{msg}");
                (msg, NamedColor::Red)
            }
        };
        if let Some(player) = recipient.and_then(|id| server.get_player_by_uuid(id)) {
            tell(&player, &msg, color);
        }
    });
    Ok(())
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
    digest: Option<String>,
}

impl Release {
    fn newer(&self, current: &str) -> Result<bool> {
        let tag = self
            .tag_name
            .strip_prefix('v')
            .ok_or("Expected a release tag like v0.1.0.")?;
        let version = Version::parse(tag).map_err(|_| "Invalid release tag.")?;
        if self.draft || self.prerelease || !version.pre.is_empty() || !version.build.is_empty() {
            return Err("Only stable releases can be installed.".into());
        }
        Ok(version > Version::parse(current).map_err(|_| "Invalid current version.")?)
    }

    fn asset(&self) -> Result<&Asset> {
        self.assets
            .iter()
            .find(|asset| {
                asset.name == ASSET
                    && (WASM_COMPONENT.len() + 1..=MAX_WASM).contains(&asset.size)
                    && asset
                        .digest
                        .as_deref()
                        .and_then(|s| s.strip_prefix("sha256:"))
                        .is_some_and(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            .ok_or_else(|| "No compatible WASM with a GitHub SHA-256 digest.".into())
    }
}

async fn update() -> Result<String> {
    let json = get(LATEST, 256 * 1024).await?;
    let release: Release =
        serde_json::from_slice(&json).map_err(|_| "Invalid GitHub release response.")?;
    if !release.newer(CURRENT)? {
        return Ok(format!("PumpkinShops {CURRENT} is up to date."));
    }
    let asset = release.asset()?;
    let tag = &release.tag_name;
    let url = format!(
        "{}/releases/download/{tag}/{ASSET}",
        env!("CARGO_PKG_REPOSITORY")
    );
    let bytes = get(&url, asset.size).await?;
    stage(Path::new("data"), asset, &bytes)?;
    Ok(format!(
        "Verified {tag} at plugins/data/PumpkinShops/{ASSET}. Linked install: restart Pumpkin. Otherwise replace plugins/{ASSET} with that file while stopped."
    ))
}

fn stage(dir: &Path, asset: &Asset, bytes: &[u8]) -> Result<()> {
    let digest = format!("sha256:{:x}", Sha256::digest(bytes));
    if !bytes.starts_with(WASM_COMPONENT)
        || bytes.len() != asset.size
        || asset.digest.as_ref() != Some(&digest)
    {
        return Err("WASM format, size or SHA-256 mismatch. No files changed.".into());
    }
    let path = dir.join(ASSET);
    let save = || -> std::io::Result<()> {
        if path.try_exists()? {
            let old = fs::read(&path)?;
            if old == bytes {
                return Ok(());
            }
            replace(dir, "pumpkin_shops.previous", &old)?;
        }
        replace(dir, ASSET, bytes)
    };
    save().map_err(|e| format!("Cannot stage release: {e}"))
}

fn replace(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let temp = dir.join("update.tmp");
    let mut file = File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, dir.join(name))
}

#[cfg(any(target_arch = "wasm32", test))]
fn github(url: &str) -> Result<(&str, &str)> {
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .ok_or("Invalid HTTPS URL.")?;
    if !matches!(
        host,
        "api.github.com"
            | "github.com"
            | "release-assets.githubusercontent.com"
            | "objects.githubusercontent.com"
    ) {
        return Err("Unexpected GitHub redirect.".into());
    }
    Ok((host, path))
}

#[cfg(target_arch = "wasm32")]
async fn get(url: &str, limit: usize) -> Result<Vec<u8>> {
    use wasip3::{
        http::{
            client,
            types::{Fields, Request, RequestOptions, Response, Scheme},
        },
        wit_bindgen::StreamResult,
        wit_future,
    };
    let mut url = url.to_owned();
    for _ in 0..4 {
        let (host, path) = github(&url)?;
        let headers = Fields::new();
        headers
            .append("user-agent", b"PumpkinShops-Updater")
            .map_err(|_| "Invalid user-agent.")?;
        let options = RequestOptions::new();
        let timeout = Some(12_000_000_000);
        options
            .set_connect_timeout(timeout)
            .and_then(|_| options.set_first_byte_timeout(timeout))
            .and_then(|_| options.set_between_bytes_timeout(timeout))
            .map_err(|_| "Cannot set HTTP timeout.")?;
        let (writer, trailers) = wit_future::new(|| Ok(None));
        drop(writer);
        let (request, _done) = Request::new(headers, None, trailers, Some(options));
        request
            .set_scheme(Some(&Scheme::Https))
            .and_then(|_| request.set_authority(Some(host)))
            .and_then(|_| request.set_path_with_query(Some(&format!("/{path}"))))
            .map_err(|_| "Invalid GitHub request.")?;
        let response = client::send(request)
            .await
            .map_err(|e| format!("GitHub connection: {e:?}. Check http.outbound."))?;
        match response.get_status_code() {
            200 => {}
            301 | 302 | 303 | 307 | 308 => {
                let redirect = response
                    .get_headers()
                    .get("location")
                    .pop()
                    .ok_or("Missing redirect URL.")?;
                url = String::from_utf8(redirect).map_err(|_| "Invalid redirect URL.")?;
                continue;
            }
            code => return Err(format!("GitHub returned HTTP {code}.")),
        }
        let (writer, reader) = wit_future::new(|| Ok(()));
        let (mut body, trailers) = Response::consume_body(response, reader);
        let mut bytes = Vec::with_capacity(limit + 1);
        loop {
            let (status, buf) = body.read(bytes).await;
            bytes = buf;
            if bytes.len() > limit {
                return Err("Response exceeds size limit.".into());
            }
            match status {
                StreamResult::Dropped => break,
                StreamResult::Complete(_) => {}
                StreamResult::Cancelled => return Err("Download cancelled.".into()),
            }
        }
        drop(writer);
        trailers.await.map_err(|_| "Incomplete download.")?;
        return Ok(bytes);
    }
    Err("Too many redirects.".into())
}

#[cfg(not(target_arch = "wasm32"))]
async fn get(_: &str, _: usize) -> Result<Vec<u8>> {
    Err("Updates require Pumpkin's WASI host.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_downgrades_unstable_tags_and_foreign_redirects() {
        let mut r = Release {
            tag_name: "v0.10.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![],
        };
        assert!(r.newer("0.9.0").unwrap());
        assert!(!r.newer("0.10.0").unwrap());
        assert!(!r.newer("1.0.0").unwrap());
        r.tag_name = "v1.0.0-rc.1".into();
        assert!(r.newer(CURRENT).is_err());
        assert!(github(LATEST).is_ok());
        assert!(github("https://github.com.example.org/plugin").is_err());
        assert!(github("http://github.com/plugin").is_err());
    }

    #[test]
    fn stages_only_verified_bytes_and_keeps_previous_version() {
        let dir = std::env::temp_dir().join(format!("shops-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(ASSET);
        fs::write(&path, b"old").unwrap();
        let bytes = [WASM_COMPONENT, &[0, 1, 0]].concat();
        let mut asset = Asset {
            name: ASSET.into(),
            size: bytes.len(),
            digest: None,
        };
        assert!(stage(&dir, &asset, &bytes).is_err());
        asset.digest = Some(format!("sha256:{:x}", Sha256::digest(&bytes)));
        let mut corrupt = bytes.clone();
        corrupt[9] = 0;
        assert!(stage(&dir, &asset, &corrupt).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        stage(&dir, &asset, &bytes).unwrap();
        stage(&dir, &asset, &bytes).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(
            fs::read(dir.join("pumpkin_shops.previous")).unwrap(),
            b"old"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
