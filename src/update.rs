use crate::*;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use semver::Version;
use std::{
    io::Read,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    process::Stdio,
    time::{Duration, SystemTime},
};

const BASE: &str = "https://github.com/yikebocai/Righty/releases";
const PUBLIC: &[u8] = include_bytes!("../assets/release.der");
const MAX: usize = 96 * 1024 * 1024;
fn target() -> Result<PathBuf> {
    Ok(home()?.join(".local/bin/righty"))
}
fn cache() -> Result<PathBuf> {
    Ok(data()?.join("updates"))
}
fn brew(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str() == "Cellar")
}
// An already-running server must keep using the stable path after an atomic
// replacement. Linux can append " (deleted)" to /proc/self/exe at that point.
pub fn executable() -> Result<PathBuf> {
    static START_PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    if let Some(path) = START_PATH.get() {
        return Ok(path.clone());
    }
    let path = resolve_executable()?;
    let _ = START_PATH.set(path.clone());
    Ok(path)
}
fn resolve_executable() -> Result<PathBuf> {
    let p = env::current_exe()?;
    if brew(&p) {
        for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
            let candidate = dir.join("righty");
            if dir.is_absolute()
                && !brew(&candidate)
                && candidate.canonicalize().ok().as_ref() == Some(&p)
            {
                return Ok(candidate);
            }
        }
    }
    Ok(p)
}
pub fn activity() -> Result<File> {
    let guard = lockfile(&data()?.join("activity.lock"))?;
    guard.lock_shared()?;
    Ok(guard)
}
fn exclusive() -> Result<File> {
    let guard = lockfile(&data()?.join("activity.lock"))?;
    guard.lock()?;
    Ok(guard)
}
fn managed() -> Result<bool> {
    let p = target()?;
    Ok(p.is_file()
        && !p.is_symlink()
        && cache()?.join("installed").is_file()
        && executable()?.canonicalize()? == p.canonicalize()?)
}
fn copy_binary(p: &Path, body: &[u8]) -> Result<()> {
    let dir = p.parent().context("invalid binary path")?;
    fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(body)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    tmp.as_file().sync_all()?;
    tmp.persist(p)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}
fn check_version(bin: &Path) -> Result<Version> {
    let out = Command::new(bin).arg("version").output()?;
    ensure!(out.status.success(), "binary self-test failed");
    Ok(Version::parse(
        std::str::from_utf8(&out.stdout)?
            .trim()
            .strip_prefix("righty ")
            .context("invalid binary")?,
    )?)
}
fn sync(bin: &Path, cfg: &Path) -> Result<()> {
    let out = Command::new(bin)
        .arg("--config")
        .arg(cfg)
        .arg("sync")
        .output()?;
    ensure!(
        out.status.success(),
        "plugin sync failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}
fn apply(cfg: &Path, bytes: &[u8], version: &Version) -> Result<()> {
    let dest = target()?;
    let root = cache()?;
    let receipt = root.join("installed");
    ensure!(
        !dest.is_symlink() && (!dest.exists() || receipt.is_file()),
        "refusing to overwrite an unmanaged {}",
        dest.display()
    );
    fs::create_dir_all(&root)?;
    let old = if dest.exists() {
        Some(fs::read(&dest)?)
    } else {
        None
    };
    if old.as_deref() == Some(bytes) {
        sync(&dest, cfg)?;
        return Ok(());
    }
    if let Some(old) = &old {
        copy_binary(&root.join("previous"), old)?;
        write(&root.join("previous.sha256"), digest(old))?;
    }
    let changed = (|| -> Result<()> {
        copy_binary(&dest, bytes)?;
        ensure!(
            check_version(&dest)? == *version,
            "unexpected release version"
        );
        sync(&dest, cfg)?;
        write(&receipt, version.to_string())?;
        Ok(())
    })();
    if let Err(err) = changed {
        if let Some(old) = old {
            copy_binary(&dest, &old)?;
            sync(&dest, cfg).with_context(|| {
                format!("restored previous executable after {err}, but failed to restore plugins")
            })?;
            bail!("{err}; restored previous version")
        }
        if dest.is_file() {
            fs::remove_file(&dest)?;
        }
        return Err(err);
    }
    Ok(())
}
pub fn install(cfg: &Path) -> Result<()> {
    let exe = env::current_exe()?;
    if brew(&exe) {
        return plugins::sync(cfg);
    }
    let _lock = exclusive()?;
    let version = Version::parse(VERSION)?;
    if target()?.is_file() && !target()?.is_symlink() && cache()?.join("installed").is_file() {
        ensure!(
            check_version(&target()?)? <= version,
            "use righty rollback to downgrade"
        );
    }
    apply(cfg, &fs::read(exe)?, &version)?;
    write(&cache()?.join("checked"), now())?;
    println!("Installed Righty {version} at {}", target()?.display());
    plugins::doctor(cfg)
}
pub fn uninstall() -> Result<()> {
    let _lock = exclusive()?;
    plugins::remove()?;
    if managed()? {
        fs::remove_file(target()?)?;
        for f in [
            "installed",
            "previous",
            "previous.sha256",
            "checked",
            "skip",
        ] {
            let p = cache()?.join(f);
            if p.is_file() {
                fs::remove_file(p)?
            }
        }
    }
    println!("Unregistered Righty. Configuration and run history retained.");
    Ok(())
}

struct Release {
    version: Version,
    asset: String,
    sha: String,
}
fn platform() -> String {
    let os = env::consts::OS;
    let arch = env::consts::ARCH;
    format!("righty-{os}-{arch}")
}
fn verify(body: &[u8], sig: &[u8], channel: &str) -> Result<Release> {
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, PUBLIC)
        .verify(body, sig)
        .map_err(|_| anyhow::anyhow!("release signature verification failed"))?;
    let mut lines = std::str::from_utf8(body)?.lines();
    let fields: Vec<_> = lines
        .next()
        .context("empty manifest")?
        .split_whitespace()
        .collect();
    ensure!(
        fields.len() == 3 && fields[0] == "righty" && fields[1] == channel,
        "invalid channel"
    );
    let version = Version::parse(fields[2])?;
    ensure!(
        channel != "stable" || version.pre.is_empty(),
        "unexpected prerelease"
    );
    let asset = platform();
    let mut entries = lines
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, file)| *file == asset);
    let sha = entries.next().context("no binary for this platform")?.0;
    ensure!(
        entries.next().is_none() && sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid release hash"
    );
    Ok(Release {
        version,
        asset,
        sha: sha.into(),
    })
}
fn download(url: &str, limit: usize) -> Result<Vec<u8>> {
    let client = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .new_agent();
    let mut body = Vec::new();
    client
        .get(url)
        .header("User-Agent", "Righty-updater")
        .call()?
        .body_mut()
        .as_reader()
        .take((limit + 1) as u64)
        .read_to_end(&mut body)?;
    ensure!(
        !body.is_empty() && body.len() <= limit,
        "invalid download size"
    );
    Ok(body)
}
fn due(root: &Path, interval: u64) -> bool {
    fs::metadata(root.join("checked"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_none_or(|d| d.as_secs() >= interval)
}
fn schedule_inner(cfg: &Path) -> Result<()> {
    if env::var_os("RIGHTY_CHILD").is_some() || !managed()? || cfg != default_config()? {
        return Ok(());
    }
    let settings = Registry::load(cfg)?.righty;
    let root = cache()?;
    if settings.auto_update && due(&root, settings.interval()?) {
        let log = File::options()
            .create(true)
            .append(true)
            .open(root.join("update.log"))?;
        let mut child = Command::new(target()?)
            .arg("auto-update")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}
pub fn schedule(cfg: &Path) {
    if let Err(e) = schedule_inner(cfg) {
        eprintln!("update check skipped: {e}")
    }
}
pub fn update(cfg: &Path, check: bool, auto: bool) -> Result<()> {
    if brew(&env::current_exe()?) {
        println!("Use brew upgrade righty");
        return Ok(());
    }
    let root = cache()?;
    let guard = lockfile(&root.join("update.lock"))?;
    if auto && guard.try_lock().is_err() {
        return Ok(());
    }
    if !auto {
        guard.lock()?
    }
    let settings = Registry::load(cfg)?.righty;
    if auto {
        if !managed()? || !settings.auto_update || !due(&root, settings.interval()?) {
            return Ok(());
        }
        write(&root.join("checked"), now())?;
    }
    let base = format!(
        "{BASE}/{}",
        if settings.channel == "beta" {
            "download/beta"
        } else {
            "latest/download"
        }
    );
    let body = download(&format!("{base}/manifest.txt"), 8192)?;
    let signature = download(&format!("{base}/manifest.sig"), 1024)?;
    let release = verify(&body, &signature, &settings.channel)?;
    let current = Version::parse(VERSION)?;
    println!("Installed {current}, available {}", release.version);
    if check || release.version <= current {
        return Ok(());
    }
    ensure!(managed()?, "use righty install first");
    if auto
        && fs::read_to_string(root.join("skip")).ok().as_deref()
            == Some(&release.version.to_string())
    {
        return Ok(());
    }
    let bytes = download(&format!("{base}/{}", release.asset), MAX)?;
    ensure!(digest(&bytes) == release.sha, "release hash mismatch");
    let _lock = exclusive()?;
    ensure!(
        managed()? && check_version(&target()?)? == current,
        "installation changed during update"
    );
    let latest = Registry::load(cfg)?.righty;
    if latest.channel != settings.channel {
        bail!("update channel changed during download")
    }
    if auto
        && (!latest.auto_update
            || fs::read_to_string(root.join("skip")).ok() == Some(release.version.to_string()))
    {
        return Ok(());
    }
    apply(cfg, &bytes, &release.version)?;
    println!("Updated to {}", release.version);
    Ok(())
}
pub fn rollback(cfg: &Path) -> Result<()> {
    let _lock = exclusive()?;
    ensure!(managed()?, "requires a managed Righty install");
    let root = cache()?;
    let bytes = fs::read(root.join("previous")).context("no previous version to restore")?;
    ensure!(
        digest(&bytes) == fs::read_to_string(root.join("previous.sha256"))?,
        "backup hash mismatch"
    );
    let version = check_version(&root.join("previous"))?;
    write(&root.join("skip"), VERSION)?;
    apply(cfg, &bytes, &version)?;
    println!("Restored {version}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MANIFEST: &[u8] = include_bytes!("../tests/fixtures/manifest.txt");
    const SIG: &[u8] = include_bytes!("../tests/fixtures/manifest.sig");

    #[test]
    fn signature_and_platform() {
        let release = verify(MANIFEST, SIG, "stable").unwrap();
        assert_eq!(release.version, Version::new(0, 0, 1));
        assert_eq!(release.asset, platform());
        assert_eq!(release.sha, "0".repeat(64));
    }
    #[test]
    fn tampering_and_channel_mismatch() {
        let mut bad = MANIFEST.to_vec();
        bad[14] ^= 1;
        assert!(verify(&bad, SIG, "stable").is_err());
        assert!(verify(MANIFEST, &SIG[1..], "stable").is_err());
        assert!(verify(MANIFEST, SIG, "beta").is_err());
    }
    #[test]
    fn daily_check() {
        let dir = tempfile::tempdir().unwrap();
        assert!(due(dir.path(), 86400));
        write(&dir.path().join("checked"), now()).unwrap();
        assert!(!due(dir.path(), 86400));
        assert!(due(dir.path(), 0));
    }
    #[test]
    fn package_manager_ownership() {
        assert!(brew(Path::new(
            "/opt/homebrew/Cellar/righty/0.2.0/bin/righty"
        )));
        assert!(!brew(Path::new("/Users/dev/.local/bin/righty")));
    }
}
