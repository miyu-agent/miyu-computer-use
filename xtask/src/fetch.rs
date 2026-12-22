//! 取随包附带的 Cua Driver：照 `cua.toml` 钉住的版本下载发行包、核对 SHA-256，只取出要发的几个文件。发行包里别的东西（光标主题的
//! 工具、GNOME 的附加组件）用不上，不带。macOS 的包里不带 Cua，不用取。
//!
//! 下载用系统自带的 `curl`（三个系统、CI 的机器上都有），代理和证书跟着系统走。下载好的留在 `target/cua/`，核对得上的不再下。

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const RELEASES: &str = "https://github.com/trycua/cua/releases/download";

/// 哪个系统都要带的：许可证和它自己的第三方声明，分发时必须附上。
const PAPERS: [&str; 2] = ["LICENSE", "THIRD_PARTY_NOTICES.md"];

/// 一个系统的发行包：从哪里下、应该是什么。
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    pub(crate) url: String,
    pub(crate) file: String,
    pub(crate) sha256: String,
}

/// 下载、核对、取出：交回写到 `to` 里的几个文件。
///
/// # Errors
///
/// `cua.toml` 里没有这个系统、下载不了、SHA-256 不对、发行包里少了要的文件、写不进 `to`。
pub fn fetch(root: &Path, system: &str, to: &Path) -> Result<Vec<PathBuf>, String> {
    let text =
        fs::read_to_string(root.join("cua.toml")).map_err(|e| format!("读不了 cua.toml：{e}"))?;
    let pin = pin(&text, system)?;
    let archive = download(&pin, &root.join("target").join("cua"))?;
    fs::create_dir_all(to).map_err(|e| format!("建不了 {}：{e}", to.display()))?;
    unpack(&archive, &wanted(system), to)
}

/// 这个系统要取出来的文件名。Windows 多一个 `cua-driver-uia.exe`：Cua 的文档说它是默认关着的内部通道，没有在 Windows 上确认
/// 用不到之前先带着。
pub(crate) fn wanted(system: &str) -> Vec<&'static str> {
    let programs: &[&str] = if system.starts_with("windows") {
        &["cua-driver.exe", "cua-driver-uia.exe"]
    } else {
        &["cua-driver"]
    };
    programs.iter().chain(&PAPERS).copied().collect()
}

/// 从 `cua.toml` 的原文里找这个系统的发行包。
pub(crate) fn pin(text: &str, system: &str) -> Result<Pin, String> {
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("cua.toml 写得不对：{e}"))?;
    let tag = table
        .get("tag")
        .and_then(toml::Value::as_str)
        .ok_or("cua.toml 里没有 tag")?;
    let entry = table.get(system).ok_or_else(|| {
        let known: Vec<&str> = table
            .iter()
            .filter(|(_, value)| value.is_table())
            .map(|(name, _)| name.as_str())
            .collect();
        format!("cua.toml 里没有 {system}，现在有的是 {}", known.join("、"))
    })?;
    let field = |name: &str| {
        entry
            .get(name)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("cua.toml 的 [{system}] 里没有 {name}"))
    };
    let file = field("file")?;
    Ok(Pin {
        url: format!("{RELEASES}/{tag}/{file}"),
        sha256: field("sha256")?.to_lowercase(),
        file,
    })
}

/// 下到 `cache` 里，交回核对过的文件。先下成 `.part`：断在半路的不会被当成下好的。
fn download(pin: &Pin, cache: &Path) -> Result<PathBuf, String> {
    let done = cache.join(&pin.file);
    if done.is_file() && verify(&done, &pin.sha256).is_ok() {
        return Ok(done);
    }
    fs::create_dir_all(cache).map_err(|e| format!("建不了 {}：{e}", cache.display()))?;
    let part = cache.join(format!("{}.part", pin.file));
    let status = Command::new("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--retry", "3", "--output"])
        .arg(&part)
        .arg(&pin.url)
        .status()
        .map_err(|e| format!("跑不了 curl：{e}"))?;
    if !status.success() {
        return Err(format!("下载不了 {}（curl：{status}）", pin.url));
    }
    verify(&part, &pin.sha256)?;
    fs::rename(&part, &done).map_err(|e| format!("改不了名 {}：{e}", part.display()))?;
    Ok(done)
}

/// 文件的 SHA-256 对不对。
pub(crate) fn verify(path: &Path, sha256: &str) -> Result<(), String> {
    let told = |e: io::Error| format!("读不了 {}：{e}", path.display());
    let mut hasher = Sha256::new();
    let mut file = File::open(path).map_err(told)?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(told)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let mut actual = String::with_capacity(64);
    for byte in hasher.finalize() {
        for half in [byte >> 4, byte & 0xf] {
            actual.extend(char::from_digit(u32::from(half), 16));
        }
    }
    if actual == sha256 {
        Ok(())
    } else {
        Err(format!(
            "{} 的 SHA-256 不对：应该是 {sha256}，实际是 {actual}",
            path.display()
        ))
    }
}

/// 从发行包里取出 `wanted` 那几个文件，平放进 `to`。少一个就算错，不发缺东西的包。
pub(crate) fn unpack(archive: &Path, wanted: &[&str], to: &Path) -> Result<Vec<PathBuf>, String> {
    let told = |e: &dyn std::fmt::Display| format!("解不了 {}：{e}", archive.display());
    let file = File::open(archive).map_err(|e| told(&e))?;
    let is_zip = archive
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
    let picker = Picker {
        wanted,
        folder: archive
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.trim_end_matches(".zip").trim_end_matches(".tar.gz"))
            .unwrap_or_default(),
    };
    let written = if is_zip {
        from_zip(file, &picker, to)
    } else {
        from_tar_gz(file, &picker, to)
    }
    .map_err(|e| told(&e))?;
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|name| !written.contains(&to.join(name)))
        .collect();
    if missing.is_empty() {
        Ok(written)
    } else {
        Err(told(&format!("里面没有 {}", missing.join("、"))))
    }
}

fn from_tar_gz(file: File, picker: &Picker, to: &Path) -> io::Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let Some(name) = picker.pick(&entry.path()?) else {
            continue;
        };
        if entry.header().entry_type().is_file() {
            written.push(write(&mut entry, name, to)?);
        }
    }
    Ok(written)
}

fn from_zip(file: File, picker: &Picker, to: &Path) -> io::Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    let mut archive = zip::ZipArchive::new(file)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let Some(name) = entry.enclosed_name().and_then(|path| picker.pick(&path)) else {
            continue;
        };
        if entry.is_file() {
            written.push(write(&mut entry, name, to)?);
        }
    }
    Ok(written)
}

/// 挑发行包里要的文件。
struct Picker<'a> {
    wanted: &'a [&'a str],
    /// Windows 的发行包外面套着一层和压缩包同名的文件夹，Linux 的没有。
    folder: &'a str,
}

impl<'a> Picker<'a> {
    /// 只认最外层的文件：别的文件夹里同名的（例如附加组件自己的许可证）不能盖掉它。
    fn pick(&self, path: &Path) -> Option<&'a str> {
        let mut parts = Vec::new();
        for part in path.components() {
            match part {
                Component::Normal(part) => parts.push(part.to_str()?),
                Component::CurDir => {}
                _ => return None,
            }
        }
        let name = match parts.as_slice() {
            [name] => name,
            [folder, name] if *folder == self.folder => name,
            _ => return None,
        };
        self.wanted.iter().copied().find(|wanted| wanted == name)
    }
}

fn write(from: &mut impl Read, name: &str, to: &Path) -> io::Result<PathBuf> {
    let path = to.join(name);
    let mut out = File::create(&path)?;
    io::copy(from, &mut out)?;
    if !PAPERS.contains(&name) {
        executable(&path)?;
    }
    Ok(path)
}

/// 打包时照文件的可执行位记，所以解出来就要有。Windows 没有这一位。
#[cfg(unix)]
fn executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "和 Unix 那一份同一个签名，调用的地方不用分系统"
)]
fn executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
