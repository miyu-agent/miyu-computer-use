use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use super::{pin, unpack, verify, wanted};

/// 一个空的临时目录，测试完删掉。
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("xtask-fetch-{name}-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("清得掉上次留下的");
        }
        fs::create_dir_all(dir.join("out")).expect("建得了");
        Scratch(dir)
    }

    fn out(&self) -> PathBuf {
        self.0.join("out")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("临时目录没删掉：{error}");
        }
    }
}

fn tar_gz(path: &Path, files: &[(&str, &str)]) {
    let out = File::create(path).expect("建得了");
    let gz = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
    let mut builder = tar::Builder::new(gz);
    for (name, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, Cursor::new(text))
            .expect("写得进");
    }
    builder
        .into_inner()
        .and_then(flate2::write::GzEncoder::finish)
        .expect("收得了尾");
}

fn zip_file(path: &Path, files: &[(&str, &str)]) {
    let mut writer = zip::ZipWriter::new(File::create(path).expect("建得了"));
    for (name, text) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("开得了一项");
        writer.write_all(text.as_bytes()).expect("写得进");
    }
    writer.finish().expect("收得了尾");
}

#[test]
fn the_repository_pins_the_systems_the_package_is_built_for() {
    let text = include_str!("../../../cua.toml");
    for system in ["linux-x86_64", "windows-x86_64"] {
        let pin = pin(text, system).expect("钉了");
        assert!(
            pin.url
                .starts_with("https://github.com/trycua/cua/releases/download/")
        );
        assert!(pin.url.ends_with(&pin.file), "{}", pin.url);
        assert!(pin.file.contains(system), "{}", pin.file);
        assert_eq!(pin.sha256.len(), 64);
    }
    let said = pin(text, "plan9-mips").expect_err("没钉");
    assert!(
        said.contains("plan9-mips") && said.contains("linux-x86_64"),
        "{said}"
    );
}

#[test]
fn only_the_outermost_files_are_taken_and_programs_can_run() {
    let scratch = Scratch::new("tar");
    let archive = scratch.0.join("cua-1.tar.gz");
    tar_gz(
        &archive,
        &[
            ("cua-driver", "program"),
            ("cua-cursor-theme", "not wanted"),
            ("LICENSE", "MIT"),
            ("THIRD_PARTY_NOTICES.md", "notices"),
            // 排在后面、同名：不能盖掉最外层的那一份。
            ("helper/LICENSE", "someone else's"),
        ],
    );
    let written = unpack(&archive, &wanted("linux-x86_64"), &scratch.out()).expect("解得出");
    assert_eq!(written.len(), 3);
    let read = |name: &str| fs::read_to_string(scratch.out().join(name)).expect("有");
    assert_eq!(read("cua-driver"), "program");
    assert_eq!(read("LICENSE"), "MIT");
    assert!(!scratch.out().join("cua-cursor-theme").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |name: &str| {
            let meta = fs::metadata(scratch.out().join(name)).expect("有");
            meta.permissions().mode() & 0o111
        };
        assert_eq!(mode("cua-driver"), 0o111, "发行包里没带可执行位也要补上");
        assert_eq!(mode("LICENSE"), 0);
    }
}

#[test]
fn the_folder_named_after_the_zip_counts_as_outermost() {
    let scratch = Scratch::new("zip");
    let archive = scratch.0.join("cua-1.zip");
    zip_file(
        &archive,
        &[
            ("cua-1/cua-driver.exe", "program"),
            ("cua-1/cua-driver-uia.exe", "helper"),
            ("cua-1/LICENSE", "MIT"),
            ("cua-1/THIRD_PARTY_NOTICES.md", "notices"),
            ("other/LICENSE", "someone else's"),
        ],
    );
    let written = unpack(&archive, &wanted("windows-x86_64"), &scratch.out()).expect("解得出");
    assert_eq!(written.len(), 3);
    assert!(
        !scratch.out().join("cua-driver-uia.exe").exists(),
        "Cua 的内部件不带"
    );
    let license = fs::read_to_string(scratch.out().join("LICENSE")).expect("有");
    assert_eq!(license, "MIT");
}

#[test]
fn a_release_without_the_license_is_refused() {
    let scratch = Scratch::new("short");
    let archive = scratch.0.join("cua-1.tar.gz");
    tar_gz(
        &archive,
        &[("cua-driver", "program"), ("THIRD_PARTY_NOTICES.md", "n")],
    );
    let said = unpack(&archive, &wanted("linux-x86_64"), &scratch.out()).expect_err("少了");
    assert!(said.contains("LICENSE"), "{said}");
}

#[test]
fn a_changed_download_is_refused() {
    let scratch = Scratch::new("sha");
    let path = scratch.0.join("file");
    fs::write(&path, "abc").expect("写得进");
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(verify(&path, abc), Ok(()));
    fs::write(&path, "abd").expect("写得进");
    let said = verify(&path, abc).expect_err("换过了");
    assert!(said.contains(abc), "{said}");
}
