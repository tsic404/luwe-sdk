use std::fs;
use std::path::{Path, PathBuf};

use crate::context::create_with_root;
use crate::elements::{DateStyle, TimeStyle};
use crate::error::ErrorCode;
use crate::version::version_with_root;

fn context(root: &Path, language: &str, zone: &str, cldr: &str) -> crate::LocaleContext {
    create_with_root(root, &[language], "DE", zone, "h23", cldr, "2024a").unwrap()
}

fn short_date(root: &Path, cldr: &str) -> String {
    let ctx = context(root, "de", "UTC", cldr);
    let instant = crate::Instant::parse("2024-11-03T05:30:00Z").unwrap();
    ctx.format_date_time(&instant, DateStyle::Short, TimeStyle::None)
        .unwrap()
        .text
}

#[test]
fn reports_library_and_installed_data_versions() {
    let root = super::data_root();
    let info = version_with_root(&root);
    assert_eq!(info.crate_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(info.api_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(info.mf2_syntax_version, "MF2 2.0");
    assert_eq!(info.cldr_versions, ["48.2.3", "49.0.0"]);
    assert_eq!(info.tzdb_versions, ["2024a", "2025b"]);
    assert_eq!(
        crate::data::fixed_root(),
        PathBuf::from("/usr/share/luwe-sdk/data")
    );

    // The manifest records the pinned datagen tag and the digest of the
    // generated blob, so the recorded provenance is reproducible offline.
    for (version, tag) in [("48.2.3", "icu@2.3.0"), ("49.0.0", "icu@2.4.0")] {
        let directory = root.join("cldr").join(version);
        let manifest = fs::read_to_string(directory.join("manifest.txt")).unwrap();
        assert!(
            manifest.contains(&format!("generator cldr-data {tag}")),
            "{version}: {manifest}"
        );
        let blob = fs::read(directory.join("blob")).unwrap();
        assert!(manifest.contains(&format!("file blob {}", crate::sha256::hex_digest(&blob))));
    }
}

#[test]
fn keeps_published_data_versions_immutable() {
    let temp = super::TempRoot::new("immutable");
    let root = temp.path();
    // The supported matrix renders identically under CLDR 48.2.3 and 49.0.0;
    // that is intended. Selecting V2 must never change V1 output.
    let v1 = short_date(root, "48.2.3");
    assert_eq!(v1, "03.11.24");
    assert_eq!(short_date(root, "49.0.0"), v1);
    assert_eq!(short_date(root, "48.2.3"), v1);

    for cldr in ["2099.1", ""] {
        let error = create_with_root(root, &["de"], "DE", "UTC", "h23", cldr, "2024a").unwrap_err();
        assert_eq!(error.code, ErrorCode::DataVersionUnavailable);
    }
    let error = create_with_root(root, &["de"], "DE", "UTC", "h23", "48.2.3", "2099a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);
}

#[test]
fn keeps_tzdb_versions_distinct_while_both_installed() {
    let root = super::data_root();
    let instant = crate::Instant::parse("2025-06-01T12:00:00Z").unwrap();
    let render = |tzdb: &str| {
        let ctx = create_with_root(
            &root,
            &["en"],
            "US",
            "America/Asuncion",
            "h23",
            "48.2.3",
            tzdb,
        )
        .unwrap();
        ctx.format_date_time(&instant, DateStyle::Medium, TimeStyle::Short)
            .unwrap()
            .text
    };
    // IANA tzdata 2025b (via 2025a) keeps Paraguay at -03 permanently;
    // 2024a still ends DST on 2025-03-23.
    assert_eq!(render("2024a"), "Jun 1, 2025, 08:00");
    assert_eq!(render("2025b"), "Jun 1, 2025, 09:00");
    // Selecting the newer version never changes the old output.
    assert_eq!(render("2024a"), "Jun 1, 2025, 08:00");
    assert_eq!(version_with_root(&root).tzdb_versions, ["2024a", "2025b"]);
}

#[test]
fn rejects_tampered_manifest_content_and_digest() {
    // Manifest tamper.
    let temp = super::TempRoot::new("manifest-tamper");
    let manifest = temp.path().join("cldr/48.2.3/manifest.txt");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str("# tampered\n");
    fs::write(&manifest, text).unwrap();
    let error =
        create_with_root(temp.path(), &["de"], "DE", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);
    assert_eq!(
        version_with_root(temp.path()).cldr_versions,
        ["49.0.0"],
        "tampered version must not be reported as installed"
    );
    assert_eq!(short_date(temp.path(), "49.0.0"), "03.11.24");

    // File content tamper.
    let temp = super::TempRoot::new("content-tamper");
    let locales = temp.path().join("cldr/48.2.3/locales.txt");
    let text = fs::read_to_string(&locales).unwrap();
    fs::write(&locales, text.replace("percent %", "percent %%")).unwrap();
    let error =
        create_with_root(temp.path(), &["de"], "DE", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);
    assert_eq!(short_date(temp.path(), "49.0.0"), "03.11.24");

    // Generated blob tamper: the manifest digest no longer matches.
    let temp = super::TempRoot::new("blob-tamper");
    let blob = temp.path().join("cldr/48.2.3/blob");
    let mut bytes = fs::read(&blob).unwrap();
    bytes[0] ^= 0xff;
    fs::write(&blob, bytes).unwrap();
    let error =
        create_with_root(temp.path(), &["de"], "DE", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);

    // Digest verification material tamper.
    let temp = super::TempRoot::new("digest-tamper");
    let digest = temp.path().join("cldr/48.2.3/manifest.sha256");
    let mut text = fs::read_to_string(&digest).unwrap();
    let first = text.chars().next().unwrap();
    let replacement = if first == '0' { '1' } else { '0' };
    text.replace_range(0..1, &replacement.to_string());
    fs::write(&digest, text).unwrap();
    let error =
        create_with_root(temp.path(), &["de"], "DE", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);

    // tzdb tamper.
    let temp = super::TempRoot::new("tzdb-tamper");
    let zones = temp.path().join("tzdb/2024a/zones.txt");
    let text = fs::read_to_string(&zones).unwrap();
    fs::write(&zones, text.replace("zone UTC", "zone UTC2")).unwrap();
    let error =
        create_with_root(temp.path(), &["de"], "DE", "UTC", "h23", "48.2.3", "2024a").unwrap_err();
    assert_eq!(error.code, ErrorCode::DataVersionUnavailable);
    assert_eq!(
        version_with_root(temp.path()).tzdb_versions,
        ["2025b"],
        "tampered version must not be reported as installed"
    );
}

struct RestoreEnv {
    tz: Option<std::ffi::OsString>,
    cwd: PathBuf,
}

impl Drop for RestoreEnv {
    fn drop(&mut self) {
        match &self.tz {
            Some(value) => std::env::set_var("TZ", value),
            None => std::env::remove_var("TZ"),
        }
        let _ = std::env::set_current_dir(&self.cwd);
    }
}

#[test]
fn ignores_host_time_zone_and_current_directory() {
    let temp = super::TempRoot::new("host-isolation");
    let en_ny = create_with_root(
        temp.path(),
        &["en"],
        "US",
        "America/New_York",
        "h12",
        "48.2.3",
        "2024a",
    )
    .unwrap();
    let instant = crate::Instant::parse("2024-11-03T05:30:00Z").unwrap();
    let expected = "11/3/24, 1:30\u{202f}AM -04:00";
    assert_eq!(
        en_ny
            .format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        expected
    );

    let _restore = RestoreEnv {
        tz: std::env::var_os("TZ"),
        cwd: std::env::current_dir().unwrap(),
    };
    std::env::set_var("TZ", "Pacific/Kiritimati");
    std::env::set_current_dir(temp.path()).unwrap();
    assert_eq!(
        en_ny
            .format_date_time(&instant, DateStyle::Short, TimeStyle::Short)
            .unwrap()
            .text,
        expected
    );
}
