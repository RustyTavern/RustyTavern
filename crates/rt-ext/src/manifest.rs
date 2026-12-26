// SPDX-License-Identifier: AGPL-3.0-or-later

//! The manifest of an extension (EXT-01, EXT-02, docs/extensions.md): what
//! `manifest.json` in its folder says, checked before it is installed.

use rt_store::extensions::{FULL_ACCESS, NewExtension, ST_PREFIX};
use rt_store::server_extensions::{AFTER_REPLY, BEFORE_PROMPT, IMPORT, SCHEDULE, SERVER};
use rt_store::{Result, StoreError};
use semver::{Version, VersionReq};
use serde::Deserialize;

/// The SDK this server runs extensions with. The same number is in
/// `sdk/ui/package.json`.
pub const SDK_VERSION: &str = "0.1.3";

pub const UI_PANEL: &str = "ui:panel";
pub const UI_MESSAGE_ACTION: &str = "ui:message-action";
pub const UI_MESSAGE_RENDERER: &str = "ui:message-renderer";
pub const UI_SLASH_COMMAND: &str = "ui:slash-command";
/// Its own storage (docs/extension-storage.md).
pub const STORAGE: &str = "storage";
/// Read the chat on screen.
pub const CHAT_READ: &str = "chat:read";
/// Add messages to the chat on screen and edit them.
pub const CHAT_WRITE: &str = "chat:write";
/// Ask the model for text.
pub const GENERATE: &str = "generate";
/// Hand over a finished character card. The app asks the user each time
/// what to do with it.
pub const CHARACTERS_CREATE: &str = "characters:create";

// Only SillyTavern extensions ask for these (EXT-07, `st.rs`).

/// Ask the model about the open chat. The answer can repeat what is in it.
pub const GENERATE_CHAT: &str = "generate:chat";
/// Add text to the prompt of the open chat.
pub const PROMPT: &str = "prompt";
/// Read the prompt of the open chat: messages, character, persona and lore.
pub const PROMPT_READ: &str = "prompt:read";
/// Keep data of its own on the open chat's messages.
pub const MESSAGE_DATA: &str = "message:data";
/// See the names and services of the user's connections.
pub const CONNECTIONS_READ: &str = "connections:read";
/// Offer the model tools to call.
pub const TOOLS: &str = "tools";

/// Read the user's characters, from its server part.
pub const CHARACTERS_READ: &str = "characters:read";
/// With a host after it: contact that host, from its server part.
pub const NET: &str = "net:";

/// Every permission a sandboxed extension can ask for, besides [`NET`].
pub const PERMISSIONS: [&str; 14] = [
    UI_PANEL,
    UI_MESSAGE_ACTION,
    UI_MESSAGE_RENDERER,
    UI_SLASH_COMMAND,
    STORAGE,
    CHAT_READ,
    CHAT_WRITE,
    GENERATE,
    CHARACTERS_CREATE,
    CHARACTERS_READ,
    BEFORE_PROMPT,
    AFTER_REPLY,
    IMPORT,
    SCHEDULE,
];
/// The ones only code in the server can use.
const FOR_SERVER: [&str; 5] = [
    CHARACTERS_READ,
    BEFORE_PROMPT,
    AFTER_REPLY,
    IMPORT,
    SCHEDULE,
];

/// Largest module, in bytes.
pub const MAX_CODE_BYTES: usize = 2 << 20;
/// Largest server part, in bytes.
pub const MAX_SERVER_BYTES: usize = 16 << 20;
/// Most hosts one extension can ask for.
const MAX_HOSTS: usize = 20;
/// How often a schedule hook can run: every 5 minutes to once a week.
const MINUTES: std::ops::RangeInclusive<i64> = 5..=7 * 24 * 60;
const MAX_NAME_CHARS: usize = 60;
const MAX_DESCRIPTION_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Isolated: reaches only what the user granted.
    #[default]
    Sandboxed,
    /// Runs in the app page and can do everything the user can.
    Trusted,
}

/// `manifest.json`. Unknown fields are refused, so a misspelled one is
/// noticed; a field from a later SDK comes with a `sdk` range that this
/// server refuses anyway.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// 1 to 64 lowercase letters, digits and `-`. Never changes.
    pub id: String,
    pub name: String,
    /// Semantic version.
    pub version: String,
    /// The SDK versions it works with, such as `^0.1`.
    pub sdk: String,
    /// The file with its module for the browser. The client reads it; kept
    /// for the check that there is one.
    #[serde(default)]
    pub main: String,
    #[serde(default)]
    pub server: Option<Server>,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
}

/// The part that runs in the server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// The file with the WASM component. The client reads it.
    pub file: String,
    /// How often [`SCHEDULE`] runs.
    #[serde(default)]
    pub every_minutes: Option<i64>,
}

fn invalid<T>(message: String) -> Result<T> {
    Err(StoreError::Invalid(format!("manifest.json: {message}")))
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// One line of text a person can read, at most `max` characters.
fn line(what: &str, text: &str, max: usize) -> Result<String> {
    let text = text.trim();
    // Characters that reorder text could make a name read as another one.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    if text.chars().count() > max || text.chars().any(hidden) {
        return invalid(format!(
            "{what} can be one line of at most {max} characters, without invisible ones"
        ));
    }
    Ok(text.to_string())
}

/// The host in a `net:` permission as [`host_of`] writes it, or `None`.
fn net_host(host: &str) -> Option<String> {
    let url = url::Url::parse(&format!("https://{host}/")).ok()?;
    let found = host_of(&url)?;
    // Anything else in the text (a path, a sign-in, a `*`) is a mistake the
    // author has to see.
    (found == host && !host.contains('*')).then_some(found)
}

/// The host of an address, with its port unless that is the usual one for
/// `https`. What a `net:` permission names.
pub fn host_of(url: &url::Url) -> Option<String> {
    let host = url.host_str().filter(|h| !h.is_empty())?;
    Some(match url.port_or_known_default()? {
        443 => host.to_string(),
        port => format!("{host}:{port}"),
    })
}

/// What a sandboxed extension needs: each permission once, in the order of
/// the list, then the hosts.
fn needs_of(m: &Manifest) -> Result<Vec<String>> {
    let mut hosts = Vec::new();
    for p in &m.permissions {
        if let Some(host) = p.strip_prefix(NET) {
            let Some(host) = net_host(host) else {
                return invalid(format!(
                    "{p:?} does not name one host; write it like net:api.example.com or \
                     net:example.com:8443, in lowercase"
                ));
            };
            hosts.push(format!("{NET}{host}"));
        } else if !PERMISSIONS.contains(&p.as_str()) {
            return invalid(format!(
                "there is no permission {p:?}; use {} or {NET}<host>",
                PERMISSIONS.join(", ")
            ));
        }
    }
    hosts.sort_unstable();
    hosts.dedup();
    if hosts.len() > MAX_HOSTS {
        return invalid(format!(
            "an extension can ask for at most {MAX_HOSTS} hosts"
        ));
    }
    let asked = |p: &str| m.permissions.iter().any(|q| q == p);
    let every = match &m.server {
        None => {
            if let Some(p) = FOR_SERVER.iter().find(|p| asked(p)) {
                return invalid(format!(
                    "{p} is for code in the server, so name it in server"
                ));
            }
            if !hosts.is_empty() {
                return invalid(format!(
                    "{} is for code in the server, so name it in server",
                    hosts[0]
                ));
            }
            None
        }
        Some(s) => s.every_minutes,
    };
    match (asked(SCHEDULE), every) {
        (true, Some(n)) if MINUTES.contains(&n) => {}
        (false, None) => {}
        (true, _) => {
            return invalid(format!(
                "{SCHEDULE} needs server.every_minutes, from {} to {}",
                MINUTES.start(),
                MINUTES.end()
            ));
        }
        (false, Some(_)) => {
            return invalid(format!(
                "server.every_minutes needs the permission {SCHEDULE}"
            ));
        }
    }
    let server = m.server.as_ref().map(|_| SERVER.to_string());
    let listed = PERMISSIONS.iter().filter(|p| asked(p));
    Ok(listed
        .map(|p| p.to_string())
        .chain(server)
        .chain(hosts)
        .collect())
}

/// What a checked manifest says about its extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    /// What it needs, or just [`FULL_ACCESS`].
    pub needs: Vec<String>,
    /// The file with its module; empty for one with only a server part.
    pub main: String,
    pub server: Option<Server>,
}

const SERVER_FILE: &str = "server.file must name the WASM file that comes with it";

/// Checks a manifest with the module for the browser (empty for none) and
/// the component for the server.
pub fn check(
    manifest: serde_json::Value,
    code: String,
    server: Option<Vec<u8>>,
) -> Result<NewExtension> {
    with_code(about(manifest)?, code, server)
}

/// Checks the files that go with a checked manifest. That the component
/// works is up to [`crate::wasm::Runner::check`].
pub fn with_code(m: About, code: String, server: Option<Vec<u8>>) -> Result<NewExtension> {
    let main = !m.main.is_empty();
    if !main && !code.is_empty() {
        return invalid("there is a module, and main does not name it".into());
    }
    match (&m.server, &server) {
        (None, None) => {}
        (Some(s), Some(bytes)) => {
            if bytes.len() > MAX_SERVER_BYTES {
                return Err(StoreError::Invalid(format!(
                    "{} is {} MB; the file for the server can be at most {} MB",
                    s.file,
                    bytes.len().div_ceil(1 << 20),
                    MAX_SERVER_BYTES >> 20
                )));
            }
        }
        _ => return invalid(SERVER_FILE.into()),
    }
    if main && code.trim().is_empty() {
        return Err(StoreError::Invalid(format!("{} is empty", m.main)));
    }
    if code.len() > MAX_CODE_BYTES {
        return Err(StoreError::Invalid(format!(
            "{} is {} KB; a module can be at most {} KB",
            m.main,
            code.len().div_ceil(1024),
            MAX_CODE_BYTES / 1024
        )));
    }
    Ok(NewExtension {
        id: m.id,
        name: m.name,
        version: m.version,
        description: m.description,
        author: m.author,
        needs: m.needs,
        code,
        server,
        every_minutes: m.server.and_then(|s| s.every_minutes),
        st: None,
    })
}

/// Checks a manifest on its own, before its files are downloaded.
pub fn about(manifest: serde_json::Value) -> Result<About> {
    let m: Manifest = match serde_json::from_value(manifest) {
        Ok(m) => m,
        Err(e) => return invalid(e.to_string()),
    };
    if m.id.starts_with(ST_PREFIX) {
        return invalid(format!(
            "ids that start with {ST_PREFIX:?} are for SillyTavern extensions"
        ));
    }
    if !valid_id(&m.id) {
        return invalid(format!(
            "id {:?} must be 1 to 64 lowercase letters, digits and '-', and not start with '-'",
            m.id
        ));
    }
    let name = line("name", &m.name, MAX_NAME_CHARS)?;
    if name.is_empty() {
        return invalid("name is empty".into());
    }
    if Version::parse(&m.version).is_err() {
        return invalid(format!(
            "version {:?} is not a semantic version such as 1.0.0",
            m.version
        ));
    }
    let Ok(range) = VersionReq::parse(&m.sdk) else {
        return invalid(format!(
            "sdk {:?} is not a version range such as ^0.1",
            m.sdk
        ));
    };
    let sdk = Version::parse(SDK_VERSION).map_err(|e| StoreError::Invalid(e.to_string()))?;
    if !range.matches(&sdk) {
        return Err(StoreError::Invalid(format!(
            "{name} needs extension SDK {}, and this server has {SDK_VERSION}. Get a version of \
             the extension made for it, or update RustyTavern.",
            m.sdk
        )));
    }
    let main = !m.main.trim().is_empty();
    if !main && m.server.is_none() {
        return invalid(
            "main must name the module, such as main.js, or server the file for the server".into(),
        );
    }
    if m.server.as_ref().is_some_and(|s| s.file.trim().is_empty()) {
        return invalid(SERVER_FILE.into());
    }
    let needs = match m.kind {
        Kind::Trusted if m.server.is_some() => {
            return invalid(
                "a trusted extension cannot have a server part; make them two extensions".into(),
            );
        }
        Kind::Trusted if m.permissions.is_empty() => vec![FULL_ACCESS.to_string()],
        Kind::Trusted => {
            return invalid(
                "a trusted extension can do everything, so leave out permissions".into(),
            );
        }
        Kind::Sandboxed => needs_of(&m)?,
    };
    Ok(About {
        id: m.id,
        name,
        version: m.version,
        description: line("description", &m.description, MAX_DESCRIPTION_CHARS)?,
        author: line("author", &m.author, MAX_NAME_CHARS)?,
        needs,
        main: if main { m.main } else { String::new() },
        server: m.server,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn with(change: Value) -> Result<NewExtension> {
        let mut m = json!({
            "id": "word-count", "name": "Word count", "version": "1.0.0", "sdk": "^0.1",
            "main": "main.js", "permissions": ["storage", "ui:panel", "storage"],
        });
        for (k, v) in change.as_object().unwrap() {
            m[k] = v.clone();
        }
        check(m, "export default () => {};".into(), None)
    }

    #[test]
    fn a_good_manifest_lists_each_permission_once() {
        let e = with(json!({})).unwrap();
        assert_eq!(e.needs, [UI_PANEL, STORAGE]);
        assert!(with(json!({ "permissions": [] })).unwrap().needs.is_empty());
    }

    #[test]
    fn a_trusted_one_needs_full_access_and_nothing_else() {
        let e = with(json!({ "kind": "trusted", "permissions": [] })).unwrap();
        assert_eq!(e.needs, [FULL_ACCESS]);
        assert!(with(json!({ "kind": "trusted" })).is_err());
        // The word itself is not a permission a sandboxed one can ask for.
        assert!(with(json!({ "permissions": ["full"] })).is_err());
    }

    #[test]
    fn bad_manifests_are_refused() {
        for bad in [
            json!({ "id": "Word" }),
            json!({ "id": "a/b" }),
            json!({ "id": "" }),
            json!({ "id": "st-dice" }),
            json!({ "permissions": ["prompt"] }),
            json!({ "name": " " }),
            json!({ "name": "two\nlines" }),
            json!({ "name": "abc\u{202e}def" }),
            json!({ "version": "1" }),
            json!({ "sdk": "^0.2" }),
            json!({ "sdk": "latest" }),
            json!({ "main": "" }),
            json!({ "permissions": ["chat:everything"] }),
            json!({ "permision": [] }),
            json!({ "kind": "core" }),
        ] {
            assert!(
                matches!(with(bad.clone()), Err(StoreError::Invalid(_))),
                "{bad}"
            );
        }
        let big = "x".repeat(MAX_CODE_BYTES + 1);
        let m = json!({"id": "a", "name": "A", "version": "1.0.0", "sdk": "0.1", "main": "m.js"});
        assert!(check(m.clone(), big, None).is_err());
        assert!(check(m, "  ".into(), None).is_err());
    }

    fn server(permissions: &[&str], server: Value) -> Result<NewExtension> {
        let m = json!({
            "id": "clock", "name": "Clock", "version": "1.0.0", "sdk": "^0.1.1",
            "server": server, "permissions": permissions,
        });
        check(m, String::new(), Some(vec![0]))
    }

    #[test]
    fn a_server_part_needs_its_own_permission_and_names_its_hosts() {
        let file = json!({ "file": "a.wasm" });
        let asked = [
            "net:b.example",
            "hook:import",
            "net:a.example:8443",
            "net:b.example",
        ];
        let e = server(&asked, file.clone()).unwrap();
        let needs = [
            "hook:import",
            "server",
            "net:a.example:8443",
            "net:b.example",
        ];
        assert_eq!(e.needs, needs);
        assert!(e.code.is_empty());

        for bad in [
            "net:",
            "net:*",
            "net:*.example.com",
            "net:https://a.example",
            "net:a.example/path",
            "net:user@a.example",
            "net:A.example",
            "net:a.example:443",
            "net:a.example ",
            "server",
        ] {
            assert!(server(&[bad], file.clone()).is_err(), "{bad}");
        }
        // Without a server part there is nothing that could use them.
        assert!(with(json!({ "permissions": ["net:a.example"] })).is_err());
        assert!(with(json!({ "permissions": ["hook:import"] })).is_err());
        assert!(
            with(json!({ "kind": "trusted", "permissions": [], "server": { "file": "a.wasm" } }))
                .is_err()
        );
        // The file has to come along, and only when it is named.
        assert!(with(json!({ "server": { "file": "a.wasm" } })).is_err());
        assert!(server(&[], Value::Null).is_err());
    }

    #[test]
    fn a_schedule_says_how_often() {
        let every = |n: i64| json!({ "file": "a.wasm", "every_minutes": n });
        let e = server(&["hook:schedule"], every(60)).unwrap();
        assert_eq!(e.every_minutes, Some(60));
        assert!(server(&["hook:schedule"], every(1)).is_err());
        assert!(server(&["hook:schedule"], json!({ "file": "a.wasm" })).is_err());
        assert!(server(&[], every(60)).is_err());
    }

    #[test]
    fn the_sdk_package_has_the_same_version() {
        let package = include_str!("../../../sdk/ui/package.json");
        let package: Value = serde_json::from_str(package).unwrap();
        assert_eq!(package["version"], SDK_VERSION);
    }
}
