use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use icu::locale::Locale;
use icu::plurals::{PluralCategory as IcuPluralCategory, PluralRules};
use icu_locale_fallback::LocaleFallbacker;
use icu_provider_adapters::fallback::LocaleFallbackProvider;
use icu_provider_blob::BlobDataProvider;

use crate::bcp47::parse_tag;
use crate::elements::PluralCategory;
use crate::error::{Error, ErrorCode, Result};
use crate::sha256::hex_digest;

pub(crate) const FIXED_DATA_ROOT: &str = "/usr/share/luwe-sdk/data";
pub(crate) const CLDR_KIND: &str = "cldr";
pub(crate) const TZDB_KIND: &str = "tzdb";

/// Buffer-backed ICU4X provider built from one verified CLDR blob.
pub(crate) type CldrProvider = LocaleFallbackProvider<BlobDataProvider>;

static PROVIDERS: LazyLock<Mutex<HashMap<String, Arc<CldrProvider>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Verified zone tables are re-parsed per context otherwise; the generated
/// tables cover years 0001-9999 and are large, so keep the parsed form.
static TZDB_PACKS: LazyLock<Mutex<HashMap<String, Arc<TzdbPack>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Clone)]
pub(crate) struct CurrencyFormat {
    pub symbol: String,
    pub prefix: bool,
}

/// Pinned data that ICU4X does not provide without `icu_experimental`:
/// the percent sign and the currency symbols/positions (C-36).
/// Decimal digits, grouping, minus sign, patterns and plural rules come
/// from the verified CLDR blob.
#[derive(Debug, Clone)]
pub(crate) struct LocaleData {
    pub percent: String,
    pub currencies: HashMap<String, CurrencyFormat>,
    pub cardinals: Vec<PluralCategory>,
}

impl LocaleData {
    pub(crate) fn cardinals(&self) -> &[PluralCategory] {
        &self.cardinals
    }
}

pub(crate) struct CldrPack {
    pub version: String,
    /// `generator` line of the manifest, e.g. `cldr-data icu@2.4.0`.
    pub generator: String,
    pub provider: Arc<CldrProvider>,
    pub locales: HashMap<String, LocaleData>,
}

impl fmt::Debug for CldrPack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CldrPack")
            .field("version", &self.version)
            .field("generator", &self.generator)
            .field("locales", &self.locales)
            .finish_non_exhaustive()
    }
}

impl CldrPack {
    pub(crate) fn supported_languages(&self) -> BTreeSet<String> {
        self.locales.keys().cloned().collect()
    }

    /// Selects the pinned formatting data for the chain language and explicit
    /// region. A language+region entry wins; otherwise the language entry
    /// applies. The returned tag is also the ICU4X locale for that entry.
    pub(crate) fn format_data(&self, language: &str, region: &str) -> Option<(&str, &LocaleData)> {
        let base = strip_region(language);
        let regional = format!("{base}-{region}");
        if let Some((tag, data)) = self.locales.get_key_value(&regional) {
            return Some((tag.as_str(), data));
        }
        self.locales
            .get_key_value(base)
            .map(|(tag, data)| (tag.as_str(), data))
    }
}

fn is_region_subtag(subtag: &str) -> bool {
    subtag.len() == 2 && subtag.chars().all(|ch| ch.is_ascii_alphabetic())
}

fn strip_region(tag: &str) -> &str {
    match tag.rsplit_once('-') {
        Some((base, last)) if is_region_subtag(last) => base,
        _ => tag,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Zone {
    pub base_offset: i64,
    /// Sorted (UTC transition instant, offset after the transition).
    pub transitions: Vec<(i64, i64)>,
}

impl Zone {
    pub(crate) fn offset_at(&self, seconds: i64) -> i64 {
        let mut offset = self.base_offset;
        for &(transition, new_offset) in &self.transitions {
            if transition <= seconds {
                offset = new_offset;
            } else {
                break;
            }
        }
        offset
    }

    /// True when the local wall clock of `seconds` falls in a repeated interval.
    pub(crate) fn is_folded(&self, seconds: i64) -> bool {
        let offset = self.offset_at(seconds);
        let local = seconds + offset;
        let mut previous = self.base_offset;
        for &(transition, new_offset) in &self.transitions {
            if new_offset < previous {
                let duplicated_start = transition + new_offset;
                let duplicated_end = transition + previous;
                if local >= duplicated_start && local < duplicated_end {
                    return true;
                }
            }
            previous = new_offset;
        }
        false
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TzdbPack {
    pub version: String,
    pub zones: HashMap<String, Zone>,
}

pub(crate) struct DataPackage {
    pub version: String,
    pub generator: Option<String>,
    /// Verified digest of `manifest.txt`, used to key parsed-pack caches.
    pub digest: String,
    files: HashMap<String, Vec<u8>>,
}

impl DataPackage {
    pub(crate) fn file(&self, name: &str) -> Result<&str> {
        std::str::from_utf8(self.bytes(name)?).map_err(|_| pack_corrupt())
    }

    pub(crate) fn bytes(&self, name: &str) -> Result<&[u8]> {
        self.files
            .get(name)
            .map(Vec::as_slice)
            .ok_or_else(pack_corrupt)
    }
}

pub(crate) fn pack_corrupt() -> Error {
    Error::new(
        ErrorCode::DataVersionUnavailable,
        "data version is missing, incomplete or corrupt",
    )
}

pub(crate) fn icu_locale(tag: &str) -> Result<Locale> {
    Locale::try_from_str(tag).map_err(|_| pack_corrupt())
}

pub(crate) fn plural_category_from_icu(category: IcuPluralCategory) -> PluralCategory {
    match category {
        IcuPluralCategory::Zero => PluralCategory::Zero,
        IcuPluralCategory::One => PluralCategory::One,
        IcuPluralCategory::Two => PluralCategory::Two,
        IcuPluralCategory::Few => PluralCategory::Few,
        IcuPluralCategory::Many => PluralCategory::Many,
        IcuPluralCategory::Other => PluralCategory::Other,
    }
}

pub(crate) fn fixed_root() -> PathBuf {
    PathBuf::from(FIXED_DATA_ROOT)
}

/// Loads and verifies one version directory. The manifest digest is checked
/// first, then every listed file against its recorded digest.
pub(crate) fn load_package(root: &Path, kind: &str, version: &str) -> Result<DataPackage> {
    if version.is_empty()
        || version.contains('/')
        || version.contains('\\')
        || version == "."
        || version == ".."
    {
        return Err(pack_corrupt());
    }
    let directory = root.join(kind).join(version);
    let manifest = fs::read(directory.join("manifest.txt")).map_err(|_| pack_corrupt())?;
    let digest_file = fs::read(directory.join("manifest.sha256")).map_err(|_| pack_corrupt())?;
    let digest_text = std::str::from_utf8(&digest_file).map_err(|_| pack_corrupt())?;
    let expected_manifest_digest = digest_text
        .split_whitespace()
        .next()
        .filter(|value| value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit()))
        .ok_or_else(pack_corrupt)?;
    let actual_manifest_digest = hex_digest(&manifest);
    if !actual_manifest_digest.eq_ignore_ascii_case(expected_manifest_digest) {
        return Err(pack_corrupt());
    }
    let manifest_text = std::str::from_utf8(&manifest).map_err(|_| pack_corrupt())?;
    let mut lines = manifest_text.lines();
    if lines.next() != Some("luwe-sdk-data 1") {
        return Err(pack_corrupt());
    }
    let mut kind_matches = false;
    let mut version_matches = false;
    let mut generator = None;
    let mut files = HashMap::new();
    for line in lines {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("kind") => {
                kind_matches = parts.next() == Some(kind) && !parts.next().is_some();
            }
            Some("version") => {
                version_matches = parts.next() == Some(version) && !parts.next().is_some();
            }
            Some("generator") => {
                let source = parts.next().ok_or_else(pack_corrupt)?;
                let tag = parts.next().ok_or_else(pack_corrupt)?;
                if parts.next().is_some()
                    || source.is_empty()
                    || tag.is_empty()
                    || generator.is_some()
                {
                    return Err(pack_corrupt());
                }
                generator = Some(format!("{source} {tag}"));
            }
            Some("file") => {
                let name = parts.next().ok_or_else(pack_corrupt)?;
                let digest = parts.next().ok_or_else(pack_corrupt)?;
                if parts.next().is_some()
                    || name.is_empty()
                    || name.contains('/')
                    || name.contains('\\')
                    || name == "."
                    || name == ".."
                    || digest.len() != 64
                    || !digest.chars().all(|ch| ch.is_ascii_hexdigit())
                    || files.contains_key(name)
                {
                    return Err(pack_corrupt());
                }
                files.insert(name.to_string(), digest.to_ascii_lowercase());
            }
            Some("") | None => continue,
            _ => return Err(pack_corrupt()),
        }
    }
    if !kind_matches || !version_matches || files.is_empty() {
        return Err(pack_corrupt());
    }
    let mut verified = HashMap::new();
    for (name, expected_digest) in files {
        let contents = fs::read(directory.join(&name)).map_err(|_| pack_corrupt())?;
        if !hex_digest(&contents).eq_ignore_ascii_case(&expected_digest) {
            return Err(pack_corrupt());
        }
        verified.insert(name, contents);
    }
    Ok(DataPackage {
        version: version.to_string(),
        generator,
        digest: actual_manifest_digest,
        files: verified,
    })
}

pub(crate) fn installed_versions(root: &Path, kind: &str) -> Vec<String> {
    let mut versions = Vec::new();
    let Ok(entries) = fs::read_dir(root.join(kind)) else {
        return versions;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if load_package(root, kind, &name).is_ok() {
            versions.push(name);
        }
    }
    versions.sort();
    versions
}

pub(crate) fn load_cldr(root: &Path, version: &str) -> Result<CldrPack> {
    let package = load_package(root, CLDR_KIND, version)?;
    let generator = package.generator.clone().ok_or_else(pack_corrupt)?;
    let mut locales = parse_locales(package.file("locales.txt")?)?;
    if locales.is_empty() {
        return Err(pack_corrupt());
    }
    let provider = cached_provider(&package.version, package.bytes("blob")?)?;
    for (tag, locale) in locales.iter_mut() {
        locale.cardinals = cardinal_categories(&provider, tag)?;
    }
    Ok(CldrPack {
        version: package.version,
        generator,
        provider,
        locales,
    })
}

/// Returns the process-wide provider for a verified blob, keyed by the
/// verified content digest so repeated context creation reuses the parsed
/// provider while distinct content never collides.
fn cached_provider(version: &str, blob: &[u8]) -> Result<Arc<CldrProvider>> {
    let key = format!("{version}:{}", hex_digest(blob));
    let mut cache = PROVIDERS.lock().map_err(|_| pack_corrupt())?;
    if let Some(provider) = cache.get(&key) {
        return Ok(Arc::clone(provider));
    }
    let blob = BlobDataProvider::try_new_from_blob(blob.to_vec().into_boxed_slice())
        .map_err(|_| pack_corrupt())?;
    let fallbacker =
        LocaleFallbacker::try_new_with_buffer_provider(&blob).map_err(|_| pack_corrupt())?;
    let provider = Arc::new(LocaleFallbackProvider::new(blob, fallbacker));
    cache.insert(key, Arc::clone(&provider));
    Ok(provider)
}

fn cardinal_categories(provider: &CldrProvider, tag: &str) -> Result<Vec<PluralCategory>> {
    let locale = icu_locale(tag)?;
    let rules = PluralRules::try_new_cardinal_with_buffer_provider(provider, (&locale).into())
        .map_err(|_| pack_corrupt())?;
    Ok(rules.categories().map(plural_category_from_icu).collect())
}

pub(crate) fn load_tzdb(root: &Path, version: &str) -> Result<Arc<TzdbPack>> {
    let package = load_package(root, TZDB_KIND, version)?;
    let key = format!("{}|{}|{}", root.display(), version, package.digest);
    if let Some(pack) = TZDB_PACKS
        .lock()
        .map_err(|_| pack_corrupt())?
        .get(&key)
        .cloned()
    {
        return Ok(pack);
    }
    let text = package.file("zones.txt")?;
    let zones = parse_zones(text)?;
    if zones.is_empty() {
        return Err(pack_corrupt());
    }
    let pack = Arc::new(TzdbPack {
        version: package.version,
        zones,
    });
    TZDB_PACKS
        .lock()
        .map_err(|_| pack_corrupt())?
        .insert(key, Arc::clone(&pack));
    Ok(pack)
}

fn parse_locales(text: &str) -> Result<HashMap<String, LocaleData>> {
    let mut locales = HashMap::new();
    let mut current_tag: Option<String> = None;
    let mut current: Option<LocaleData> = None;

    let mut finish = |tag: &Option<String>, data: &mut Option<LocaleData>| -> Result<()> {
        let Some(tag) = tag else {
            return Ok(());
        };
        let Some(data) = data.take() else {
            return Err(pack_corrupt());
        };
        if data.percent.is_empty() || data.currencies.is_empty() {
            return Err(pack_corrupt());
        }
        locales.insert(tag.clone(), data);
        Ok(())
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let directive = parts.next().unwrap_or_default();
        let rest = parts.next().unwrap_or_default().trim();
        if directive == "locale" {
            finish(&current_tag, &mut current)?;
            let tag = parse_tag(rest).map_err(|_| pack_corrupt())?;
            current_tag = Some(tag.into_string());
            current = Some(empty_locale());
            continue;
        }
        if directive == "end" {
            finish(&current_tag, &mut current)?;
            current_tag = None;
            continue;
        }
        let Some(data) = current.as_mut() else {
            return Err(pack_corrupt());
        };
        match directive {
            "percent" => data.percent = rest.to_string(),
            "currency" => {
                let mut fields = rest.split_whitespace();
                let code = fields.next().ok_or_else(pack_corrupt)?;
                let position = fields.next().ok_or_else(pack_corrupt)?;
                let symbol = fields.next().ok_or_else(pack_corrupt)?;
                if fields.next().is_some()
                    || code.len() != 3
                    || !code.chars().all(|ch| ch.is_ascii_uppercase())
                {
                    return Err(pack_corrupt());
                }
                data.currencies.insert(
                    code.to_string(),
                    CurrencyFormat {
                        symbol: symbol.to_string(),
                        prefix: match position {
                            "prefix" => true,
                            "suffix" => false,
                            _ => return Err(pack_corrupt()),
                        },
                    },
                );
            }
            _ => return Err(pack_corrupt()),
        }
    }
    finish(&current_tag, &mut current)?;
    Ok(locales)
}

fn empty_locale() -> LocaleData {
    LocaleData {
        percent: String::new(),
        currencies: HashMap::new(),
        cardinals: Vec::new(),
    }
}

fn parse_zones(text: &str) -> Result<HashMap<String, Zone>> {
    let mut zones = HashMap::new();
    let mut current_name: Option<String> = None;
    let mut current: Option<Zone> = None;
    let mut finish = |name: &Option<String>, zone: &mut Option<Zone>| -> Result<()> {
        let Some(name) = name else {
            return Ok(());
        };
        let Some(zone) = zone.take() else {
            return Err(pack_corrupt());
        };
        zones.insert(name.clone(), zone);
        Ok(())
    };
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let directive = parts.next().unwrap_or_default();
        match directive {
            "zone" => {
                finish(&current_name, &mut current)?;
                let name = parts.next().ok_or_else(pack_corrupt)?;
                if parts.next().is_some() || name.is_empty() {
                    return Err(pack_corrupt());
                }
                current_name = Some(name.to_string());
                current = Some(Zone {
                    base_offset: 0,
                    transitions: Vec::new(),
                });
            }
            "end" => {
                finish(&current_name, &mut current)?;
                current_name = None;
            }
            "base" => {
                let offset = parts.next().ok_or_else(pack_corrupt)?;
                if parts.next().is_some() {
                    return Err(pack_corrupt());
                }
                current.as_mut().ok_or_else(pack_corrupt)?.base_offset =
                    offset.parse().map_err(|_| pack_corrupt())?;
            }
            "transition" => {
                let instant = parts.next().ok_or_else(pack_corrupt)?;
                let offset = parts.next().ok_or_else(pack_corrupt)?;
                if parts.next().is_some() {
                    return Err(pack_corrupt());
                }
                let seconds = crate::elements::Instant::parse(instant)
                    .map_err(|_| pack_corrupt())?
                    .seconds;
                let offset: i64 = offset.parse().map_err(|_| pack_corrupt())?;
                let zone = current.as_mut().ok_or_else(pack_corrupt)?;
                if zone
                    .transitions
                    .last()
                    .is_some_and(|&(previous, _)| previous >= seconds)
                {
                    return Err(pack_corrupt());
                }
                zone.transitions.push((seconds, offset));
            }
            _ => return Err(pack_corrupt()),
        }
    }
    finish(&current_name, &mut current)?;
    Ok(zones)
}
