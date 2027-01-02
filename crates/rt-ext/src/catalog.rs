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
/// An extension's `CHANGELOG.md`.
pub const MAX_CHANGELOG_BYTES: usize = 256 << 10;
pub const CHANGELOG: &str = "CHANGELOG.md";

/// Where an extension's `CHANGELOG.md` is. It is only shown, so it is no
/// part of [`Package::pin`] and no reason to refuse an install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Notes {
    #[default]
    None,
    /// Comes with the program.
    Included(&'static str),
    /// Reviewed for the catalog.
    Pinned(Pinned),
    /// Next to the manifest at an address.
    At(Url),
}

/// What one version of an extension changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub version: String,
    pub text: String,
}

/// The sections of a changelog after `installed`, up to and including
/// `offered`, newest first. A section starts with `## <version>`; any other
/// `##` heading ends it.
pub fn changes(log: &str, installed: &str, offered: &str) -> Vec<Change> {
    let (Ok(old), Ok(new)) = (Version::parse(installed), Version::parse(offered)) else {
        return Vec::new();
    };
    let mut sections: Vec<(Version, String)> = Vec::new();
    let mut inside = false;
    for line in log.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let version = heading_version(heading)
                .filter(|v| *v > old && *v <= new && sections.iter().all(|(s, _)| s != v));
            inside = version.is_some();
            sections.extend(version.map(|v| (v, String::new())));
        } else if inside && let Some((_, text)) = sections.last_mut() {
            // Characters that reorder text could make it read as something else.
            text.extend(line.chars().filter(|c| {
                *c == '\t'
                    || !(c.is_control()
                        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
            }));
            text.push('\n');
        }
    }
    sections.sort_by(|a, b| b.0.cmp(&a.0));
    sections
        .into_iter()
        .map(|(version, text)| Change {
            version: version.to_string(),
            text: text.trim().to_string(),
        })
        .filter(|c| !c.text.is_empty())
        .collect()
}

/// `1.2.0`, `v1.2.0`, `[1.2.0]`, each with anything after a space.
fn heading_version(heading: &str) -> Option<Version> {
    let word = heading.split_whitespace().next()?;
    let word = word.trim_start_matches('[');
    let word = word.split(']').next()?;
    Version::parse(word.strip_prefix('v').unwrap_or(word)).ok()
}

/// A file of an extension, and what has to be in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub url: Url,
    /// In lowercase hex.
    pub sha256: String,
}

impl Pinned {
    /// The file at `url`, pinned to what is in it now.
    pub fn new(url: Url, bytes: &[u8]) -> Pinned {
        Pinned {
            url,
            sha256: sha256(bytes),
        }
    }

    pub fn is(&self, bytes: &[u8]) -> bool {
        sha256(bytes) == self.sha256
    }
}

/// An extension whose files can be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub about: About,
    /// Its module; `None` for one with only a server part.
    pub module: Option<Pinned>,
    /// The WASM file for the server, when it has one.
    pub server: Option<Pinned>,
    pub notes: Notes,
}

/// The content of a package's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    pub module: Option<Vec<u8>>,
    pub server: Option<Vec<u8>>,
}

/// An extension that comes with RustyTavern, and its module. An update of
/// the program brings a newer version, which waits for an admin like any
/// other update.
struct Included {
    manifest: &'static str,
    code: &'static str,
    changelog: &'static str,
}

const INCLUDED: [Included; 1] = [Included {
    manifest: include_str!("../../../extensions/card-creator/manifest.json"),
    code: include_str!("../../../extensions/card-creator/main.js"),
    changelog: include_str!("../../../extensions/card-creator/CHANGELOG.md"),
}];

/// The extensions in this program, each with its module. Their module has an
/// address without a host, because nothing is downloaded.
pub fn included() -> &'static [(Package, Files)] {
    static READ: LazyLock<Vec<(Package, Files)>> =
        LazyLock::new(|| INCLUDED.iter().filter_map(Included::read).collect());
    &READ
}

impl Included {
    /// `None` for a manifest with a mistake, which a test rules out.
    fn read(&self) -> Option<(Package, Files)> {
        let about = manifest::about(serde_json::from_str(self.manifest).ok()?).ok()?;
        // Git for Windows may have changed the line ends.
        let code = self.code.replace("\r\n", "\n").into_bytes();
        let module = Url::parse(&format!("included:{}", about.id)).ok()?;
        let package = Package {
            about,
            module: Some(Pinned::new(module, &code)),
            server: None,
            notes: Notes::Included(self.changelog),
        };
        let files = Files {
            module: Some(code),
            server: None,
        };
        Some((package, files))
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
    /// One hash for all its files. That of the module when there is no other,
    /// which is what servers before 0.5 stored with an installed extension.
    pub fn sha256(&self) -> String {
        match (&self.module, &self.server) {
            (Some(module), None) => module.sha256.clone(),
            (module, server) => {
                let hash = |f: &Option<Pinned>| f.as_ref().map(|f| f.sha256.clone());
                sha256(json!([hash(module), hash(server)]).to_string().as_bytes())
            }
        }
    }

    /// How often it runs by itself.
    pub fn every_minutes(&self) -> Option<i64> {
        self.about.server.as_ref()?.every_minutes
    }

    /// One value for everything a person is shown before installing, and the
    /// files. The client sends it back, so what gets installed is what was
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
            self.every_minutes(),
            self.sha256()
        ]);
        sha256(all.to_string().as_bytes())
    }

    /// The first file whose content is not the pinned one.
    pub fn wrong(&self, files: &Files) -> Option<&Pinned> {
        [(&self.module, &files.module), (&self.server, &files.server)]
            .into_iter()
            .filter_map(|(pinned, bytes)| Some((pinned.as_ref()?, bytes)))
            .find(|(pinned, bytes)| !bytes.as_ref().is_some_and(|b| pinned.is(b)))
            .map(|(pinned, _)| pinned)
    }

    /// The extension, ready to install, from the content of its files.
    pub fn open(self, files: Files) -> Result<NewExtension> {
        let Ok(code) = String::from_utf8(files.module.unwrap_or_default()) else {
            return Err(StoreError::Invalid(format!(
                "{} is not a text file, so it cannot be a module",
                self.about.main
            )));
        };
        manifest::with_code(self.about, code, files.server)
    }

    /// What this offers someone who has `installed`. The same version with
    /// other files, permissions or interval counts as an update, because not
    /// every author raises the number; an older one never does.
    pub fn compare(&self, installed: &Watched) -> Checked {
        let same = self.sha256() == installed.sha256
            && self.about.needs == installed.needs
            && self.every_minutes() == installed.every_minutes;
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
            sha256: self.sha256(),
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
    /// The file `main` names: an address, or a path from the index.
    #[serde(default)]
    module: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    /// The file `server` names, in the same way.
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    server_sha256: Option<String>,
    /// Its `CHANGELOG.md`, in the same way. Both or neither.
    #[serde(default)]
    changelog: Option<String>,
    #[serde(default)]
    changelog_sha256: Option<String>,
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

/// A file of an entry. `named`: the manifest names one, so the entry has to
/// say where it is and what is in it.
fn read_file(
    base: &Url,
    named: bool,
    (field, address): (&str, Option<String>),
    (hash_field, hash): (&str, Option<String>),
) -> std::result::Result<Option<Pinned>, String> {
    if !named {
        return match address.or(hash) {
            None => Ok(None),
            Some(_) => Err(format!(
                "its entry has a {field} file that its manifest does not name"
            )),
        };
    }
    let Some(address) = address else {
        return Err(format!("its entry has no {field} address"));
    };
    let url = base
        .join(&address)
        .map_err(|e| format!("its {field} address is not valid ({e})"))?;
    let Some(hash) = hash else {
        return Err(format!(
            "its entry has no {hash_field}, so nobody can tell whether the {field} file is the \
             reviewed one"
        ));
    };
    let sha256 = hash.to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("its {hash_field} is not a SHA-256 hash"));
    }
    Ok(Some(Pinned { url, sha256 }))
}

fn read_entry(base: &Url, raw: Value) -> std::result::Result<(Package, Option<Url>), String> {
    let raw: RawEntry = serde_json::from_value(raw).map_err(|e| e.to_string())?;
    let about = manifest::about(raw.manifest).map_err(|e| e.user_message())?;
    let module = read_file(
        base,
        !about.main.is_empty(),
        ("module", raw.module),
        ("sha256", raw.sha256),
    )?;
    let server = read_file(
        base,
        about.server.is_some(),
        ("server", raw.server),
        ("server_sha256", raw.server_sha256),
    )?;
    // It becomes a link in the app.
    let page = raw
        .page
        .and_then(|p| Url::parse(&p).ok())
        .filter(|p| matches!(p.scheme(), "http" | "https"));
    // A mistake here costs the notes, not the extension.
    let notes = read_file(
        base,
        true,
        ("changelog", raw.changelog),
        ("changelog_sha256", raw.changelog_sha256),
    )
    .ok()
    .flatten()
    .map_or(Notes::None, Notes::Pinned);
    let package = Package {
        about,
        module,
        server,
        notes,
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

/// The address of a file that `field` of the manifest at `manifest` names.
/// It has to be on the same site, which is the one the admin chose to trust.
pub fn file_url(manifest: &Url, field: &str, file: &str) -> Result<Url> {
    manifest
        .join(file)
        .ok()
        .filter(|f| f.origin() == manifest.origin())
        .ok_or_else(|| {
            StoreError::Invalid(format!(
                "manifest.json: {field} {file:?} must be a file next to it"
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
            let notes = match &p.notes {
                Notes::Pinned(f) => Some(f.clone()),
                _ => None,
            };
            let raw = listed["extensions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["manifest"]["id"] == e.id.as_str());
            assert_eq!(
                notes.is_some(),
                raw.is_some_and(|r| !r["changelog"].is_null() || !r["changelog_sha256"].is_null()),
                "{}: its changelog fields are not usable",
                e.id
            );
            for file in [&p.module, &p.server, &notes].into_iter().flatten() {
                assert_eq!(file.url.scheme(), "https", "{}", e.id);
                // A file kept in this repository changes with it.
                let Some(path) = file.url.as_str().strip_prefix(repo.as_str()) else {
                    continue;
                };
                let mut bytes = std::fs::read(root.join(path)).unwrap();
                if p.server.as_ref() != Some(file) {
                    // Git for Windows may have changed the line ends.
                    let code = String::from_utf8(bytes).unwrap();
                    bytes = code.replace("\r\n", "\n").into_bytes();
                }
                assert_eq!(sha256(&bytes), file.sha256, "the hash of {path}");
                let beside = root.join(path).with_file_name("manifest.json");
                let manifest: Value =
                    serde_json::from_slice(&std::fs::read(beside).unwrap()).unwrap();
                assert_eq!(manifest::about(manifest).unwrap(), p.about, "{}", e.id);
            }
        }
        let clock = read_index(&base(), &bytes)
            .unwrap()
            .into_iter()
            .find(|e| e.id == "story-clock");
        assert!(clock.unwrap().package.unwrap().server.is_some());
    }

    #[test]
    fn every_included_extension_can_be_installed() {
        let all = included();
        assert_eq!(all.len(), INCLUDED.len(), "a manifest is not valid");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bytes = std::fs::read(root.join("catalog/extensions.json")).unwrap();
        let listed = read_index(&base(), &bytes).unwrap();
        for (p, files) in all {
            let id = p.about.id.clone();
            assert_eq!(p.wrong(files), None, "{id}");
            // The one in the program would hide the one in the catalog.
            assert!(!listed.iter().any(|e| e.id == id), "{id} is in the catalog");
            assert!(!p.about.needs.iter().any(|n| n == "full"), "{id}");
            p.clone().open(files.clone()).unwrap();
        }
    }

    /// An entry with a module and a server part.
    fn clock(change: Value) -> Value {
        let mut e = entry("clock", json!({}));
        e["manifest"]["sdk"] = json!("^0.1.1");
        e["manifest"]["server"] = json!({"file": "server.wasm"});
        e["server"] = json!("https://cdn.example/clock/server.wasm");
        e["server_sha256"] = json!(sha256(b"wasm"));
        for (k, v) in change.as_object().unwrap() {
            e[k] = v.clone();
        }
        e
    }

    #[test]
    fn a_server_part_needs_its_own_address_and_hash() {
        let read = |e: Value| index(json!([e])).remove(0).package;
        let p = read(clock(json!({}))).unwrap();
        let server = p.server.unwrap();
        assert_eq!(server.url.path(), "/clock/server.wasm");
        assert!(server.is(b"wasm"));
        for (change, says) in [
            (json!({"server_sha256": null}), "no server_sha256"),
            (json!({"server_sha256": "abc"}), "server_sha256 is not"),
            (json!({"server": null}), "no server address"),
            (json!({"sha256": null}), "no sha256"),
            (json!({"module": null}), "no module address"),
        ] {
            let why = read(clock(change)).unwrap_err();
            assert!(why.contains(says), "{why}");
        }
        // A file the manifest does not name would never be installed.
        let extra = entry("notes", json!({"server": "a.wasm"}));
        assert!(read(extra).unwrap_err().contains("does not name"));

        let mut only = clock(json!({"module": null, "sha256": null}));
        only["manifest"]["main"] = json!("");
        assert_eq!(read(only).unwrap().module, None);
    }

    #[test]
    fn every_file_has_to_be_the_pinned_one() {
        let p = index(json!([clock(json!({}))])).remove(0).package.unwrap();
        let files = |module: &[u8], server: Option<&[u8]>| Files {
            module: Some(module.to_vec()),
            server: server.map(<[u8]>::to_vec),
        };
        assert_eq!(p.wrong(&files(b"code", Some(b"wasm"))), None);
        assert_eq!(p.wrong(&files(b"other", Some(b"wasm"))), p.module.as_ref());
        for server in [Some(&b"other"[..]), None] {
            assert_eq!(p.wrong(&files(b"code", server)), p.server.as_ref());
        }
        let mut other = p.clone();
        other.server.as_mut().unwrap().sha256 = sha256(b"other");
        assert_ne!(p.sha256(), other.sha256());
        assert_ne!(p.pin(), other.pin());
        // What is stored with an installed extension stays the same.
        assert_eq!(package(json!({})).sha256(), sha256(b"code"));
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
            got[0]
                .package
                .as_ref()
                .unwrap()
                .module
                .as_ref()
                .unwrap()
                .url
                .as_str(),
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
        let module = p.module.as_ref().unwrap();
        assert!(module.is(b"code") && !module.is(b"code "));
        let mut more = p.clone();
        more.about.needs.push("chat:read".into());
        let mut other = p.clone();
        other.module.as_mut().unwrap().sha256 = sha256(b"other");
        assert_ne!(p.pin(), more.pin());
        assert_ne!(p.pin(), other.pin());
        assert_eq!(p.pin(), package(json!({"page": "https://a.example"})).pin());
        let bytes = Files {
            module: Some(vec![0xff, 0xfe]),
            server: None,
        };
        assert!(p.open(bytes).is_err());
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
            every_minutes: None,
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
    fn another_interval_is_an_update_unless_the_version_is_older() {
        let every = |minutes: i64| {
            let mut e = clock(json!({}));
            e["manifest"]["server"]["every_minutes"] = json!(minutes);
            e["manifest"]["permissions"] = json!(["hook:schedule"]);
            index(json!([e])).remove(0).package.unwrap()
        };
        let p = every(1440);
        let installed = |version: &str| Watched {
            id: "clock".into(),
            origin: rt_store::extension_sources::Origin::Catalog,
            sha256: p.sha256(),
            user_id: None,
            version: version.into(),
            needs: p.about.needs.clone(),
            every_minutes: Some(1440),
        };
        assert_eq!(p.compare(&installed("1.2.0")), Checked::Current);
        let found = every(5).compare(&installed("1.2.0"));
        assert!(matches!(found, Checked::Update(_)), "{found:?}");
        assert_eq!(every(5).compare(&installed("2.0.0")), Checked::Current);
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
    fn a_file_is_on_the_site_of_the_manifest() {
        let manifest = Url::parse("https://a.example/x/manifest.json").unwrap();
        let file = |name: &str| file_url(&manifest, "main", name).map(|u| u.to_string());
        assert_eq!(
            file("./dist/m.js").unwrap(),
            "https://a.example/x/dist/m.js"
        );
        for bad in [
            "https://b.example/m.js",
            "//b.example/m.js",
            "http://a.example/m.js",
            "https://a.example:8443/m.js",
            "data:,x",
        ] {
            assert!(file(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn notes_are_the_versions_after_the_installed_one() {
        let log = "# Notes\n\n## Unreleased\nsoon\n## 1.2.0\n- two\n\n### Fixed\n- it\n\
                   ## [1.3.0] - 2026-01-01\nthree \u{202e}x\n## v1.1.0\none\n## 1.0.0\nfirst\n";
        let got = changes(log, "1.0.0", "1.3.0");
        let got: Vec<_> = got
            .iter()
            .map(|c| (c.version.as_str(), c.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("1.3.0", "three x"),
                ("1.2.0", "- two\n\n### Fixed\n- it"),
                ("1.1.0", "one")
            ]
        );
        assert_eq!(changes(log, "1.1.0", "1.2.0").len(), 1);
        assert_eq!(changes(log, "1.3.0", "1.3.0"), []);
        assert_eq!(changes("no headings", "1.0.0", "2.0.0"), []);
    }

    #[test]
    fn a_changelog_needs_its_hash_and_never_hides_the_entry() {
        let hash = sha256(b"log");
        let p = package(json!({"changelog": "CHANGELOG.md", "changelog_sha256": hash}));
        assert!(matches!(p.notes, Notes::Pinned(ref f) if f.is(b"log")));
        assert_eq!(p.pin(), package(json!({})).pin());
        for bad in [
            json!({"changelog": "CHANGELOG.md"}),
            json!({"changelog_sha256": "x"}),
        ] {
            assert_eq!(package(bad).notes, Notes::None);
        }
    }

    #[test]
    fn the_included_changelogs_name_their_version() {
        for (p, _) in included() {
            let Notes::Included(log) = p.notes else {
                panic!("{} has no changelog", p.about.id);
            };
            let top = changes(log, "0.0.0", &p.about.version);
            assert_eq!(
                top.first().map(|c| c.version.as_str()),
                Some(p.about.version.as_str())
            );
        }
    }
}
