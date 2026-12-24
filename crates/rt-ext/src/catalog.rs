// SPDX-License-Identifier: AGPL-3.0-or-later

//! The extension catalog and extensions installed from an address (EXT-06,
//! docs/extensions.md): reading the index, checking a download against its
//! pinned hash, and telling whether a version is newer. No network here.

use std::sync::LazyLock;

use rt_store::extension_sources::{Checked, Newer, Watched};
use rt_store::extensions::NewExtension;
use rt_store::{Result, StoreError};
use semver::Version;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::manifest::{self, About};

/// The index in the RustyTavern repository. Every change to it is a
/// reviewed pull request.
pub const CATALOG_URL: &str =
    "https://raw.githubusercontent.com/RustyTavern/RustyTavern/main/catalog/extensions.json";
/// The index format this server reads. A server skips an entry it cannot
/// use, so this only goes up when old servers would misread the file.
const FORMAT: u64 = 1;
pub const MAX_INDEX_BYTES: usize = 4 << 20;
/// `manifest.json` behind an address.
pub const MAX_MANIFEST_BYTES: usize = 64 << 10;

/// An extension whose module can be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub about: About,
    /// Where its module is.
    pub module: Url,
    /// The SHA-256 its module must have, in lowercase hex.
    pub sha256: String,
}

/// An extension that comes with RustyTavern, and its module. An update of
/// the program brings a newer version, which waits for an admin like any
/// other update.
struct Included {
    manifest: &'static str,
    code: &'static str,
}

const INCLUDED: [Included; 1] = [Included {
    manifest: include_str!("../../../extensions/card-creator/manifest.json"),
    code: include_str!("../../../extensions/card-creator/main.js"),
}];

/// The extensions in this program, each with its module. Their module has an
/// address without a host, because nothing is downloaded.
pub fn included() -> &'static [(Package, Vec<u8>)] {
    static READ: LazyLock<Vec<(Package, Vec<u8>)>> =
        LazyLock::new(|| INCLUDED.iter().filter_map(Included::read).collect());
    &READ
}

impl Included {
    /// `None` for a manifest with a mistake, which a test rules out.
    fn read(&self) -> Option<(Package, Vec<u8>)> {
        let about = manifest::about(serde_json::from_str(self.manifest).ok()?).ok()?;
        // Git for Windows may have changed the line ends.
        let code = self.code.replace("\r\n", "\n").into_bytes();
        let module = Url::parse(&format!("included:{}", about.id)).ok()?;
        let sha256 = sha256(&code);
        let package = Package {
            about,
            module,
            sha256,
        };
        Some((package, code))
    }
}

/// One extension of the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// A web page about it.
    pub page: Option<Url>,
    /// Or why this server cannot use it, such as an SDK it does not have.
    pub package: std::result::Result<Package, String>,
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Package {
    /// One value for everything a person is shown before installing, and the
    /// module. The client sends it back, so what gets installed is what was
    /// on screen.
    pub fn pin(&self) -> String {
        let a = &self.about;
        let all = json!([
            a.id,
            a.name,
            a.version,
            a.description,
            a.author,
            a.needs,
            self.sha256
        ]);
        sha256(all.to_string().as_bytes())
    }

    /// Whether these bytes are the pinned module.
    pub fn is_module(&self, bytes: &[u8]) -> bool {
        sha256(bytes) == self.sha256
    }

    /// The extension, ready to install, from the module's bytes.
    pub fn open(self, bytes: Vec<u8>) -> Result<NewExtension> {
        let Ok(code) = String::from_utf8(bytes) else {
            return Err(StoreError::Invalid(format!(
                "{} is not a text file, so it cannot be a module",
                self.about.main
            )));
        };
        manifest::with_code(self.about, code, None)
    }

    /// What this offers someone who has `installed`. The same version with
    /// another module or other permissions counts as an update, because not
    /// every author raises the number; an older one never does.
    pub fn compare(&self, installed: &Watched) -> Checked {
        let same = self.sha256 == installed.sha256 && self.about.needs == installed.needs;
        let newer = match (
            Version::parse(&self.about.version),
            Version::parse(&installed.version),
        ) {
            (Ok(new), Ok(old)) => new > old || (new == old && !same),
            _ => !same,
        };
        if !newer {
            return Checked::Current;
        }
        Checked::Update(Newer {
            version: self.about.version.clone(),
            needs: self.about.needs.clone(),
            sha256: self.sha256.clone(),
        })
    }
}

#[derive(Deserialize)]
struct Index {
    format: u64,
    extensions: Vec<Value>,
}

/// An entry as the index has it. Unknown fields are allowed: a later server
/// may read more.
#[derive(Deserialize)]
struct RawEntry {
    /// The extension's `manifest.json`, whole.
    manifest: Value,
    /// Its module: an address, or a path from the index.
    module: String,
    sha256: String,
    #[serde(default)]
    page: Option<String>,
}

/// Reads the index that came from `base`. One bad entry does not hide the
/// others: it says what is wrong with it.
pub fn read_index(base: &Url, bytes: &[u8]) -> std::result::Result<Vec<Entry>, String> {
    let index: Index =
        serde_json::from_slice(bytes).map_err(|e| format!("it is not a catalog file ({e})"))?;
    if index.format != FORMAT {
        return Err(format!(
            "it has format {}, and this server reads format {FORMAT}; update RustyTavern",
            index.format
        ));
    }
    let mut entries: Vec<Entry> = Vec::new();
    for raw in index.extensions {
        // Without an id there is nothing to show or install.
        let Some(id) = raw["manifest"]["id"].as_str().map(str::to_string) else {
            continue;
        };
        if entries.iter().any(|e| e.id == id) {
            continue;
        }
        let name = raw["manifest"]["name"].as_str().unwrap_or(&id).to_string();
        entries.push(match read_entry(base, raw) {
            Ok((package, page)) => Entry {
                id,
                name: package.about.name.clone(),
                page,
                package: Ok(package),
            },
            Err(why) => Entry {
                id,
                name,
                page: None,
                package: Err(why),
            },
        });
    }
    Ok(entries)
}

/// Checks a manifest whose files are downloaded. Only the module is: one with
/// a part for the server comes from its folder.
pub fn about_download(manifest: Value) -> Result<About> {
    let about = manifest::about(manifest)?;
    if about.server.is_some() {
        return Err(StoreError::Invalid(format!(
            "{} has a part that runs on the server, so download its folder and choose Install \
             from a folder",
            about.name
        )));
    }
    Ok(about)
}

fn read_entry(base: &Url, raw: Value) -> std::result::Result<(Package, Option<Url>), String> {
    let raw: RawEntry = serde_json::from_value(raw).map_err(|e| e.to_string())?;
    let about = about_download(raw.manifest).map_err(|e| e.user_message())?;
    let module = base
        .join(&raw.module)
        .map_err(|e| format!("its module address is not valid ({e})"))?;
    let sha256 = raw.sha256.to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("its sha256 is not a SHA-256 hash".into());
    }
    // It becomes a link in the app.
    let page = raw
        .page
        .and_then(|p| Url::parse(&p).ok())
        .filter(|p| matches!(p.scheme(), "http" | "https"));
    let package = Package {
        about,
        module,
        sha256,
    };
    Ok((package, page))
}

/// The address of `manifest.json` for what someone pasted: that file, a
/// folder ending in `/`, or a GitHub page of a repository, folder or file.
pub fn manifest_url(raw: &str) -> Result<Url> {
    let refuse = || {
        StoreError::Invalid(format!(
            "{raw:?} is not the address of an extension. Paste the address of its manifest.json, \
             or of its folder or repository on GitHub"
        ))
    };
    let mut url = Url::parse(raw.trim()).map_err(|_| refuse())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(refuse());
    }
    url.set_fragment(None);
    if matches!(url.host_str(), Some("github.com" | "www.github.com")) {
        return github(&url).ok_or_else(refuse);
    }
    if url.path().ends_with('/') {
        url = url.join("manifest.json").map_err(|_| refuse())?;
    }
    if !url.path().ends_with(".json") {
        return Err(refuse());
    }
    Ok(url)
}

/// The file behind a GitHub page. A branch with a `/` in its name cannot be
/// told from a folder; the address of the raw file works for those.
fn github(page: &Url) -> Option<Url> {
    let parts: Vec<&str> = page.path_segments()?.filter(|p| !p.is_empty()).collect();
    let (owner, repo, at, path) = match parts.as_slice() {
        [owner, repo] => (owner, repo, &"HEAD", &[][..]),
        [owner, repo, "tree" | "blob", at, path @ ..] => (owner, repo, at, path),
        _ => return None,
    };
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let mut path = path.join("/");
    if !path.ends_with(".json") {
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str("manifest.json");
    }
    // The parts come out of a parsed address, so they are already escaped.
    Url::parse(&format!(
        "https://raw.githubusercontent.com/{owner}/{repo}/{at}/{path}"
    ))
    .ok()
}

/// The address of the module that the manifest at `manifest` names. It has
/// to be on the same site, which is the one the admin chose to trust.
pub fn module_url(manifest: &Url, about: &About) -> Result<Url> {
    manifest
        .join(&about.main)
        .ok()
        .filter(|m| m.origin() == manifest.origin())
        .ok_or_else(|| {
            StoreError::Invalid(format!(
                "manifest.json: main {:?} must be a file next to it",
                about.main
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse(CATALOG_URL).unwrap()
    }

    fn entry(id: &str, change: Value) -> Value {
        let mut e = json!({
            "manifest": {"id": id, "name": "Notes", "version": "1.2.0", "sdk": "^0.1",
                         "main": "main.js", "permissions": ["storage"]},
            "module": "https://cdn.example/notes/main.js",
            "sha256": sha256(b"code"),
        });
        for (k, v) in change.as_object().unwrap() {
            e[k] = v.clone();
        }
        e
    }

    fn index(entries: Value) -> Vec<Entry> {
        let text = json!({"format": 1, "extensions": entries}).to_string();
        read_index(&base(), text.as_bytes()).unwrap()
    }

    fn package(change: Value) -> Package {
        index(json!([entry("notes", change)]))
            .remove(0)
            .package
            .unwrap()
    }

    /// The catalog in this repository is what every server downloads, so a
    /// mistake in it must not pass review.
    #[test]
    fn the_catalog_in_this_repository_is_sound() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bytes = std::fs::read(root.join("catalog/extensions.json")).unwrap();
        let listed: Value = serde_json::from_slice(&bytes).unwrap();
        let entries = read_index(&base(), &bytes).unwrap();
        assert_eq!(
            entries.len(),
            listed["extensions"].as_array().unwrap().len(),
            "an entry has no id, or two have the same one"
        );
        let repo = base().join("..").unwrap();
        for e in entries {
            let p = e
                .package
                .unwrap_or_else(|why| panic!("{} cannot be used: {why}", e.id));
            assert_eq!(p.module.scheme(), "https", "{}", e.id);
            // A module kept in this repository changes with it.
            if let Some(path) = p.module.as_str().strip_prefix(repo.as_str()) {
                let code = std::fs::read_to_string(root.join(path)).unwrap();
                // Git for Windows may have changed the line ends.
                let code = code.replace("\r\n", "\n");
                assert_eq!(sha256(code.as_bytes()), p.sha256, "sha256 of {}", e.id);
                let beside = root.join(path).with_file_name("manifest.json");
                let manifest: Value =
                    serde_json::from_slice(&std::fs::read(beside).unwrap()).unwrap();
                assert_eq!(manifest::about(manifest).unwrap(), p.about, "{}", e.id);
            }
        }
    }

    #[test]
    fn every_included_extension_can_be_installed() {
        let all = included();
        assert_eq!(all.len(), INCLUDED.len(), "a manifest is not valid");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bytes = std::fs::read(root.join("catalog/extensions.json")).unwrap();
        let listed = read_index(&base(), &bytes).unwrap();
        for (p, code) in all {
            let id = p.about.id.clone();
            assert!(p.is_module(code), "{id}");
            // The one in the program would hide the one in the catalog.
            assert!(!listed.iter().any(|e| e.id == id), "{id} is in the catalog");
            assert!(!p.about.needs.iter().any(|n| n == "full"), "{id}");
            p.clone().open(code.clone()).unwrap();
        }
    }

    #[test]
    fn one_with_a_server_part_says_how_to_install_it() {
        let mut clock = entry("clock", json!({}));
        clock["manifest"]["sdk"] = json!("^0.1.1");
        clock["manifest"]["server"] = json!({"file": "server.wasm"});
        let why = index(json!([clock])).remove(0).package.unwrap_err();
        assert!(why.contains("Install from a folder"), "{why}");
    }

    #[test]
    fn a_bad_entry_says_why_and_leaves_the_others() {
        let mut later = entry("later", json!({}));
        later["manifest"]["sdk"] = json!("^9");
        let got = index(json!([
            entry("good", json!({"module": "../x/main.js", "page": "https://a.example/", "new": 1})),
            entry("good", json!({})),
            entry("bad-hash", json!({"sha256": "abc"})),
            later,
            {"manifest": {}},
            entry("script", json!({"page": "javascript:alert(1)"})),
        ]));
        let ids: Vec<_> = got.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["good", "bad-hash", "later", "script"]);
        assert_eq!(
            got[0].package.as_ref().unwrap().module.as_str(),
            "https://raw.githubusercontent.com/RustyTavern/RustyTavern/main/x/main.js"
        );
        assert!(got[1].package.as_ref().unwrap_err().contains("sha256"));
        assert!(got[2].package.as_ref().unwrap_err().contains("SDK ^9"));
        assert_eq!(got[3].page, None);

        assert!(read_index(&base(), b"<html>").is_err());
        let next = br#"{"format": 2, "extensions": []}"#;
        assert!(
            read_index(&base(), next)
                .unwrap_err()
                .contains("update RustyTavern")
        );
    }

    #[test]
    fn the_pin_covers_what_is_shown_and_the_module() {
        let p = package(json!({}));
        assert!(p.is_module(b"code") && !p.is_module(b"code "));
        let mut more = p.clone();
        more.about.needs.push("chat:read".into());
        let mut other = p.clone();
        other.sha256 = sha256(b"other");
        assert_ne!(p.pin(), more.pin());
        assert_ne!(p.pin(), other.pin());
        assert_eq!(p.pin(), package(json!({"page": "https://a.example"})).pin());
        assert!(p.open(vec![0xff, 0xfe]).is_err());
    }

    #[test]
    fn only_something_newer_is_an_update() {
        let p = package(json!({}));
        let installed = |version: &str, code: &[u8], needs: &[&str]| Watched {
            id: "notes".into(),
            origin: rt_store::extension_sources::Origin::Catalog,
            sha256: sha256(code),
            user_id: None,
            version: version.into(),
            needs: needs.iter().map(|n| n.to_string()).collect(),
        };
        let update = |w: &Watched| matches!(p.compare(w), Checked::Update(_));
        assert!(!update(&installed("1.2.0", b"code", &["storage"])));
        assert!(!update(&installed("1.10.0-beta", b"old", &["storage"])));
        assert!(update(&installed("1.1.9", b"old", &["storage"])));
        assert!(update(&installed("1.2.0", b"old", &["storage"])));
        assert!(update(&installed("1.2.0", b"code", &[])));
        assert!(!update(&installed("2.0.0", b"new", &[])));
    }

    #[test]
    fn addresses_people_paste() {
        let raw = "https://raw.githubusercontent.com/ada/notes";
        for (from, to) in [
            (
                "https://github.com/ada/notes",
                format!("{raw}/HEAD/manifest.json"),
            ),
            (
                "https://github.com/ada/notes.git",
                format!("{raw}/HEAD/manifest.json"),
            ),
            (
                "https://github.com/ada/notes/tree/v1/ext/",
                format!("{raw}/v1/ext/manifest.json"),
            ),
            (
                "https://github.com/ada/notes/blob/main/a/manifest.json#L3",
                format!("{raw}/main/a/manifest.json"),
            ),
            (
                " https://a.example/x/ ",
                "https://a.example/x/manifest.json".into(),
            ),
            (
                "https://a.example/m.json?v=2",
                "https://a.example/m.json?v=2".into(),
            ),
        ] {
            assert_eq!(manifest_url(from).unwrap().as_str(), to, "{from}");
        }
        for bad in [
            "notes",
            "ftp://a.example/manifest.json",
            "https://a.example/main.js",
            "https://github.com/ada",
            "https://github.com/ada/notes/issues/1",
        ] {
            assert!(manifest_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_module_is_on_the_site_of_the_manifest() {
        let manifest = Url::parse("https://a.example/x/manifest.json").unwrap();
        let mut about = package(json!({})).about;
        let mut module = |main: &str| {
            about.main = main.into();
            module_url(&manifest, &about).map(|u| u.to_string())
        };
        assert_eq!(
            module("./dist/m.js").unwrap(),
            "https://a.example/x/dist/m.js"
        );
        for bad in [
            "https://b.example/m.js",
            "//b.example/m.js",
            "http://a.example/m.js",
            "data:,x",
        ] {
            assert!(module(bad).is_err(), "{bad}");
        }
    }
}
