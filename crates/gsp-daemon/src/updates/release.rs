use super::{
    Source,
    package::{self, Download, Package},
};
use gsp_core::{UpdateStatus, VERSION};
use reqwest::{Client, redirect::Policy};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, time::Duration};
use tempfile::NamedTempFile;
use tokio::sync::watch;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

pub(super) async fn check(
    source: Source,
    dir: &Path,
    ready: Option<&str>,
    progress: watch::Sender<UpdateStatus>,
) -> Result<Option<Download>, UpdateStatus> {
    let failed = |reason: &str| UpdateStatus::Failed(reason.into());
    let (api, host) = match source {
        Source::GitHub => (
            "https://api.github.com".to_owned(),
            "https://github.com".to_owned(),
        ),
        Source::Fixture(addr) => (format!("http://{addr}"), format!("http://{addr}")),
        Source::Disabled => return Err(failed("Update checks are unavailable.")),
    };
    let client = client(source).map_err(|_| failed("Couldn’t reach GitHub."))?;
    let Some(release) = latest(&client, &api).await.map_err(failed)? else {
        return Ok(None);
    };
    let tag = release
        .tag_name
        .strip_prefix('v')
        .ok_or_else(|| failed("Invalid release version."))?;
    let version = Version::parse(tag).map_err(|_| failed("Invalid release version."))?;
    if !package::newer_stable(&version, ready.unwrap_or(VERSION)) {
        return Ok(None);
    }
    let name = package::name(tag);
    let url = format!("{host}/WodenJay/graspace/releases/download/v{tag}/{name}");
    let asset = release.assets.into_iter().find(|asset| asset.name == name);
    download(&client, &url, dir, tag, asset, progress)
        .await
        .map(Some)
        .map_err(|reason| UpdateStatus::DownloadFailed {
            version: tag.into(),
            reason: reason.into(),
        })
}

fn client(source: Source) -> reqwest::Result<Client> {
    let builder = Client::builder();
    let builder = match source {
        Source::GitHub => builder.https_only(true).redirect(Policy::limited(5)),
        _ => builder.no_proxy().redirect(Policy::none()),
    };
    builder
        .referer(false)
        .user_agent("Graspace")
        .read_timeout(Duration::from_secs(15))
        .build()
}

async fn latest(client: &Client, api: &str) -> Result<Option<Release>, &'static str> {
    let mut response = client
        .get(format!("{api}/repos/WodenJay/graspace/releases/latest"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                "GitHub took too long to respond."
            } else {
                "Couldn’t reach GitHub."
            }
        })?;
    match response.status().as_u16() {
        200 => (),
        404 => return Ok(None),
        403 | 429 => return Err("GitHub limited requests. Try again later."),
        500..=599 => return Err("GitHub is temporarily unavailable."),
        _ => return Err("Couldn’t reach GitHub."),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Couldn’t read the release.")?
    {
        if bytes.len() + chunk.len() > 10 * 1024 * 1024 {
            return Err("Invalid release information.");
        }
        bytes.extend_from_slice(&chunk);
    }
    let release: Release =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid release information.")?;
    Ok((!release.draft && !release.prerelease).then_some(release))
}

async fn download(
    client: &Client,
    url: &str,
    dir: &Path,
    version: &str,
    asset: Option<Asset>,
    progress: watch::Sender<UpdateStatus>,
) -> Result<Download, &'static str> {
    const INTERRUPTED: &str = "The download was interrupted.";
    const SAVE: &str = "Couldn’t save the download.";
    let asset = asset
        .filter(|a| a.size > 0)
        .ok_or("No package for this platform.")?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Couldn’t verify this download. Try again later.")?;
    let report = |percent| {
        progress.send_replace(UpdateStatus::Downloading {
            version: version.into(),
            percent,
        })
    };
    report(0);
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(30 * 60))
        .send()
        .await
        .map_err(|_| INTERRUPTED)?;
    if response.status() != 200 {
        return Err("The package is unavailable.");
    }
    fs::create_dir_all(dir).map_err(|_| SAVE)?;
    let mut file = NamedTempFile::new_in(dir).map_err(|_| SAVE)?;
    let mut hash = Sha256::new();
    let mut received = 0u64;
    let mut percent = 0;
    while let Some(chunk) = response.chunk().await.map_err(|_| INTERRUPTED)? {
        received += chunk.len() as u64;
        if received > asset.size {
            return Err(INTERRUPTED);
        }
        file.write_all(&chunk).map_err(|_| SAVE)?;
        hash.update(&chunk);
        let next = (received.saturating_mul(100) / asset.size) as u8;
        if next != percent {
            percent = next;
            report(percent);
        }
    }
    if received != asset.size {
        return Err(INTERRUPTED);
    }
    if !digest.eq_ignore_ascii_case(&format!("{:x}", hash.finalize())) {
        return Err("The download was damaged. Try again.");
    }
    file.as_file().sync_all().map_err(|_| SAVE)?;
    Ok(Download {
        package: Package {
            version: version.into(),
            digest: digest.into(),
        },
        file,
    })
}

#[test]
fn github_updates_use_https_proxy() {
    use std::{env, net::TcpListener};

    if env::var_os("GSP_TEST_PROXY_CHILD").is_some() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                // A direct connection must also stay on loopback.
                let client = client(Source::GitHub).unwrap();
                let request = latest(&client, "https://127.0.0.1:1");
                let _ = tokio::time::timeout(Duration::from_secs(1), request).await;
            });
        return;
    }

    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let status = crate::upgrade::hidden(&env::current_exe().unwrap())
        .arg("github_updates_use_https_proxy")
        .env("GSP_TEST_PROXY_CHILD", "1")
        .env_remove("https_proxy")
        .env(
            "HTTPS_PROXY",
            format!("http://{}", proxy.local_addr().unwrap()),
        )
        .env_remove("no_proxy")
        .env("NO_PROXY", "example.invalid")
        .status()
        .unwrap();
    assert!(status.success());
    proxy.set_nonblocking(true).unwrap();
    proxy.accept().expect("update check bypassed HTTPS_PROXY");
}
