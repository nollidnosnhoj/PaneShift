//! On-demand updates. Both entry points use the same stable release and digest.
use super::path_wide;
use reqwest::blocking::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Cursor, Read, Write},
    path::Path,
    ptr::null_mut,
    time::Duration,
};
use windows_sys::Win32::{
    Storage::FileSystem::ReplaceFileW,
    System::Console::{ATTACH_PARENT_PROCESS, AttachConsole},
};

const LATEST: &str = "https://api.github.com/repos/nollidnosnhoj/PaneShift/releases/latest";
const DOWNLOAD: &str = "https://github.com/nollidnosnhoj/PaneShift/releases/download";
const ARCHIVE: &str = "PaneShift-portable.zip";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_SIZE: u64 = 64 * 1024 * 1024;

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
    digest: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct Update {
    pub version: Version,
    digest: [u8; 32],
}

fn select(bytes: &[u8], current: &Version) -> Result<Option<Update>, String> {
    let release: Release = serde_json::from_slice(bytes).map_err(|_| "Invalid GitHub response.")?;
    let version = release
        .tag_name
        .strip_prefix('v')
        .and_then(|tag| Version::parse(tag).ok())
        .filter(|v| v.pre.is_empty() && v.build.is_empty())
        .ok_or("Invalid stable release tag.")?;
    if release.draft || release.prerelease {
        return Err("Expected a published stable release.".into());
    }
    if version <= *current {
        return Ok(None);
    }
    let digest = release
        .assets
        .iter()
        .find(|a| a.name == ARCHIVE)
        .and_then(|a| a.digest.as_deref())
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Missing portable ZIP or SHA-256 digest.")?;
    let digest =
        std::array::from_fn(|i| u8::from_str_radix(&digest[i * 2..i * 2 + 2], 16).unwrap());
    Ok(Some(Update { version, digest }))
}

fn bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read update data.")?;
    if bytes.len() as u64 > limit {
        return Err("Update exceeds the size limit.".into());
    }
    Ok(bytes)
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let response = Client::builder()
        .user_agent(concat!("PaneShift/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .build()
        .and_then(|client| client.get(url).send())
        .and_then(|r| r.error_for_status())
        .map_err(|e| match e.status() {
            Some(code) => format!("GitHub returned HTTP {}. Try again later.", code.as_u16()),
            None => "Could not reach GitHub. Check your connection.".into(),
        })?;
    bounded(response, limit)
}

pub(super) fn check() -> Result<Option<Update>, String> {
    select(
        &get(LATEST, 1024 * 1024)?,
        &Version::parse(VERSION).unwrap(),
    )
}

fn unpack(bytes: &[u8], digest: &[u8; 32]) -> Result<Vec<u8>, String> {
    if Sha256::digest(bytes).as_slice() != digest {
        return Err("Update failed SHA-256 verification.".into());
    }
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Invalid portable ZIP.")?;
    // Never extract paths or run scripts supplied by the archive.
    let entry = archive
        .by_name("PaneShift.exe")
        .map_err(|_| "Missing PaneShift.exe in ZIP.")?;
    let exe = bounded(entry, MAX_SIZE)?;
    let pe = exe
        .get(60..64)
        .map(|offset| u32::from_le_bytes(offset.try_into().unwrap()) as usize);
    if !exe.starts_with(b"MZ") || !pe.is_some_and(|i| exe.get(i..i + 6) == Some(b"PE\0\0\x64\x86"))
    {
        return Err("Expected a Windows x64 executable.".into());
    }
    Ok(exe)
}

fn replace(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = tempfile::Builder::new()
        .prefix(".paneshift-")
        .tempdir_in(target.parent().unwrap())?;
    let staged = dir.path().join("PaneShift.exe");
    let mut file = File::create_new(&staged)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);

    // Windows can rename a mapped image to a backup while it remains running.
    let backup = target.with_extension("exe.previous");
    let ok = unsafe {
        ReplaceFileW(
            path_wide(target).as_ptr(),
            path_wide(&staged).as_ptr(),
            path_wide(&backup).as_ptr(),
            0,
            null_mut(),
            null_mut(),
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        // ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 leaves the original under its backup name.
        if err.raw_os_error()
            == Some(windows_sys::Win32::Foundation::ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 as i32)
        {
            fs::rename(backup, target)?;
        }
        return Err(err);
    }
    Ok(())
}

impl Update {
    pub fn download(&self) -> Result<Vec<u8>, String> {
        let url = format!("{DOWNLOAD}/v{}/{ARCHIVE}", self.version);
        unpack(&get(&url, MAX_SIZE)?, &self.digest)
    }
}

pub(super) fn install(bytes: &[u8]) -> Result<(), String> {
    let target = std::env::current_exe().map_err(|_| "Cannot locate PaneShift.")?;
    replace(&target, bytes).map_err(|e| format!("Cannot replace PaneShift.exe: {e}"))
}

fn command() -> Result<String, String> {
    let mut args = std::env::args_os().skip(2);
    let check_only = match args.next() {
        None => false,
        Some(arg) if arg == "--check" && args.next().is_none() => true,
        _ => return Err("Usage: PaneShift.exe update [--check]".into()),
    };
    let Some(update) = check()? else {
        return Ok(format!("PaneShift {VERSION} is up to date."));
    };
    if check_only {
        return Ok(format!(
            "PaneShift {} available (current: {VERSION}).",
            update.version
        ));
    }
    install(&update.download()?)?;
    Ok(format!(
        "Installed PaneShift {}. Restart PaneShift if running.",
        update.version
    ))
}

pub(crate) fn cli() -> i32 {
    // GUI subsystem processes don't automatically inherit a console.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    match command() {
        Ok(message) => {
            let _ = writeln!(io::stdout(), "{message}");
            0
        }
        Err(message) => {
            let _ = writeln!(io::stderr(), "{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn only_newer_stable_releases_with_a_portable_digest() {
        let current = Version::new(0, 9, 0);
        let mut release = json!({
            "tag_name": "v0.10.0", "draft": false, "prerelease": false,
            "assets": [{"name": ARCHIVE, "digest": format!("sha256:{}", "ab".repeat(32))}]
        });
        let parse = |value: &serde_json::Value| select(value.to_string().as_bytes(), &current);
        let update = parse(&release).unwrap().unwrap();
        assert_eq!(update.version, Version::new(0, 10, 0));
        assert_eq!(update.digest, [0xab; 32]);
        for tag in ["v0.9.0", "v0.8.5"] {
            release["tag_name"] = json!(tag);
            assert!(parse(&release).unwrap().is_none());
        }
        for tag in ["v1.0", "v1.0.0-beta", "v1.0.0+build", "v1.0.0/other"] {
            release["tag_name"] = json!(tag);
            assert!(parse(&release).is_err());
        }
        release["tag_name"] = json!("v1.0.0");
        for flag in ["draft", "prerelease"] {
            release[flag] = json!(true);
            assert!(parse(&release).is_err());
            release[flag] = json!(false);
        }
        release["assets"][0]["name"] = json!("PaneShift-source.zip");
        assert!(parse(&release).is_err());
        release["assets"][0]["name"] = json!(ARCHIVE);
        for bad in [
            json!(null),
            json!("sha256:bad"),
            json!("sha256:".to_owned() + &"gg".repeat(32)),
        ] {
            release["assets"][0]["digest"] = bad;
            assert!(parse(&release).is_err());
        }
    }

    fn archive(name: &str, data: &[u8]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn verifies_digest_limits_and_exact_executable_entry() {
        let mut exe = [0; 128];
        exe[..2].copy_from_slice(b"MZ");
        exe[60] = 64;
        exe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        let bytes = archive("PaneShift.exe", &exe);
        let digest = Sha256::digest(&bytes).into();
        assert_eq!(unpack(&bytes, &digest).unwrap(), exe);
        assert!(unpack(&bytes, &[0; 32]).is_err());
        for invalid in [
            vec![],
            archive("../PaneShift.exe", &exe),
            archive("PaneShift.exe", b"invalid"),
        ] {
            assert!(unpack(&invalid, &Sha256::digest(&invalid).into()).is_err());
        }
        assert!(bounded(&exe[..], 127).is_err());
        assert_eq!(bounded(&exe[..], 128).unwrap(), exe);
    }

    #[test]
    fn replacement_preserves_previous_binary_and_cleans_staging() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("PaneShift.exe");
        let backup = dir.path().join("PaneShift.exe.previous");
        fs::write(&target, b"original").unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        assert!(replace(&target, b"blocked").is_err());
        drop(lock);
        assert_eq!(fs::read(&target).unwrap(), b"original");
        replace(&target, b"first").unwrap();
        assert_eq!(fs::read(&backup).unwrap(), b"original");
        replace(&target, b"second").unwrap();
        assert_eq!(fs::read(&backup).unwrap(), b"first");
        assert_eq!(fs::read(&target).unwrap(), b"second");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
