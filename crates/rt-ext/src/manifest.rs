// SPDX-License-Identifier: AGPL-3.0-or-later

//! The manifest of a UI extension (EXT-01, docs/extensions.md): what
//! `manifest.json` in its folder says, checked before it is installed.

use rt_store::extensions::{FULL_ACCESS, NewExtension, ST_PREFIX};
use rt_store::{Result, StoreError};
use semver::{Version, VersionReq};
use serde::Deserialize;

/// The SDK this server runs extensions with. The same number is in
/// `sdk/ui/package.json`.
pub const SDK_VERSION: &str = "0.1.1";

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

/// Every permission a sandboxed extension can ask for.
pub const PERMISSIONS: [&str; 8] = [
    UI_PANEL,
    UI_MESSAGE_ACTION,
    UI_MESSAGE_RENDERER,
    UI_SLASH_COMMAND,
    STORAGE,
    CHAT_READ,
    CHAT_WRITE,
    GENERATE,
];

/// Largest module, in bytes.
pub const MAX_CODE_BYTES: usize = 2 << 20;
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
    /// The file with its module. The client reads it; kept for the check
    /// that there is one.
    pub main: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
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
    /// The file with its module.
    pub main: String,
}

/// Checks a manifest and its module.
pub fn check(manifest: serde_json::Value, code: String) -> Result<NewExtension> {
    with_code(about(manifest)?, code)
}

/// Checks the module that goes with a checked manifest.
pub fn with_code(m: About, code: String) -> Result<NewExtension> {
    if code.trim().is_empty() {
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
        st: None,
    })
}

/// Checks a manifest on its own, before its module is downloaded.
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
    if m.main.trim().is_empty() {
        return invalid("main must name the module, such as main.js".into());
    }
    let needs = match m.kind {
        Kind::Trusted if m.permissions.is_empty() => vec![FULL_ACCESS.to_string()],
        Kind::Trusted => {
            return invalid(
                "a trusted extension can do everything, so leave out permissions".into(),
            );
        }
        Kind::Sandboxed => {
            if let Some(p) = m
                .permissions
                .iter()
                .find(|p| !PERMISSIONS.contains(&p.as_str()))
            {
                return invalid(format!(
                    "there is no permission {p:?}; use {}",
                    PERMISSIONS.join(", ")
                ));
            }
            // In the order of the list, once each.
            PERMISSIONS
                .iter()
                .filter(|p| m.permissions.iter().any(|q| q == *p))
                .map(|p| p.to_string())
                .collect()
        }
    };
    Ok(About {
        id: m.id,
        name,
        version: m.version,
        description: line("description", &m.description, MAX_DESCRIPTION_CHARS)?,
        author: line("author", &m.author, MAX_NAME_CHARS)?,
        needs,
        main: m.main,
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
        check(m, "export default () => {};".into())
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
        assert!(check(m.clone(), big).is_err());
        assert!(check(m, "  ".into()).is_err());
    }

    #[test]
    fn the_sdk_package_has_the_same_version() {
        let package = include_str!("../../../sdk/ui/package.json");
        let package: Value = serde_json::from_str(package).unwrap();
        assert_eq!(package["version"], SDK_VERSION);
    }
}
