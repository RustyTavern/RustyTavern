// SPDX-License-Identifier: AGPL-3.0-or-later

//! The SillyTavern extensions this server can run (EXT-07,
//! docs/extension-sandbox.md). Each is pinned to one commit and every file
//! to its hash. Moving a pin is a change here, tested end to end, so an
//! extension's own `auto_update` never applies.

use rt_store::extensions::{NewExtension, StFiles};
use rt_store::{Result, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::manifest::{
    CHAT_READ, CHAT_WRITE, CONNECTIONS_READ, GENERATE, GENERATE_CHAT, MESSAGE_DATA, PROMPT,
    PROMPT_READ, STORAGE, TOOLS, UI_SLASH_COMMAND,
};

/// Most tools one extension can offer, and the size of their descriptions.
const MAX_TOOLS: usize = 16;
const MAX_TOOL_BYTES: usize = 16 << 10;
/// Tool names are `<extension id>_<name>`; services allow 64 characters.
const MAX_TOOL_NAME: usize = 40;

/// One extension, as pinned.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct StExtension {
    pub id: &'static str,
    /// Its key in SillyTavern's settings, chat metadata and `message.extra`.
    pub key: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub author: &'static str,
    pub description: &'static str,
    /// `owner/name` on GitHub.
    pub repo: &'static str,
    pub commit: &'static str,
    /// Exactly what its island is given.
    pub needs: &'static [&'static str],
    pub script: &'static str,
    pub style: &'static str,
    /// The global function its manifest names as `generate_interceptor`.
    pub interceptor: Option<&'static str>,
    /// Path and BLAKE3 of every file it needs.
    #[serde(skip)]
    pub files: &'static [(&'static str, &'static str)],
}

pub const CATALOG: [StExtension; 3] = [
    StExtension {
        id: "st-dice",
        key: "dice",
        name: "D&D Dice",
        version: "2.0.0",
        author: "Cohee",
        description: "Rolls dice from a menu, with /roll, or when the model asks.",
        repo: "SillyTavern/Extension-Dice",
        commit: "b246732fc4c4181ab1d2a324ca3494b2aaba64d4",
        needs: &[UI_SLASH_COMMAND, STORAGE, CHAT_WRITE, TOOLS],
        script: "index.js",
        style: "style.css",
        interceptor: None,
        files: &[
            (
                "index.js",
                "1ba97157cbc5aa6df7a36f63f29f1d23eeb6d5e2a0962d692ed87387592d60c1",
            ),
            (
                "style.css",
                "1bc90a6a09c1c61ba6397efaeaa788e26e0786c5ec32b7b4fe4aec79db05d7c9",
            ),
            (
                "button.html",
                "dbe534d820ecc6eba41031a9a8ca36eb4156cc3dfa049df151c895d069991114",
            ),
            (
                "dropdown.html",
                "5b4327a4707c68cf2a8448c5269b5163005bf8ebef6cd6c06219467a8b6fd817",
            ),
            (
                "settings.html",
                "c4fa91c44dff1fff3f9b0b2407553c00b27363b1db1cd4b0a1f3c52ecba3d9ce",
            ),
        ],
    },
    StExtension {
        id: "st-objective",
        key: "objective",
        name: "Objective",
        version: "1.0.0",
        author: "Ouoertheo",
        description: "Sets a goal for the character, breaks it into tasks and checks them off.",
        repo: "SillyTavern/Extension-Objective",
        commit: "65a81836c0fe915a864f8a03bb0155996d430e4a",
        needs: &[UI_SLASH_COMMAND, STORAGE, GENERATE, GENERATE_CHAT, PROMPT],
        script: "index.js",
        style: "style.css",
        interceptor: None,
        files: &[
            (
                "index.js",
                "ac8c75f7137657cea577ab3c199a5935dc75bd5a0442c3c819bdca7e19044820",
            ),
            (
                "style.css",
                "a1195bd859a1f23a8cf779a70068c99b3bb9eee8f27d3c90f3c2347a91e7d317",
            ),
            (
                "settings.html",
                "d0162cb480b6bc48595d2828f471e60909a3092c701937dfbacb5ed2bec04062",
            ),
        ],
    },
    StExtension {
        id: "st-wtracker",
        key: "WTracker",
        name: "WTracker",
        version: "0.1.1",
        author: "bmen25124",
        description: "Tracks details of a scene, such as time, place and clothes, on each message.",
        repo: "bmen25124/SillyTavern-WTracker",
        commit: "5e027df0319baa6dcc3560468ea5360767d8833f",
        needs: &[
            STORAGE,
            CHAT_READ,
            GENERATE,
            PROMPT,
            PROMPT_READ,
            MESSAGE_DATA,
            CONNECTIONS_READ,
        ],
        script: "dist/index.js",
        style: "dist/style.css",
        interceptor: Some("wtrackerGenerateInterceptor"),
        files: &[
            (
                "dist/index.js",
                "45a575beb243a49bc055803e97283ffe5ff12d57c61f9c2fbbe39ee3c1454684",
            ),
            (
                "dist/style.css",
                "60cfcb6f573df022d6afb762c5af0888d4e28b9ecc6cd935a6f358e8f92d39c4",
            ),
            (
                "templates/buttons.html",
                "142e4216a709f5b1f11617fe8b53cc733232e526a3734063de4bb71c584492a8",
            ),
            (
                "templates/modify_schema_popup.html",
                "e88e9e2c51f7ed197eb5da00bf196a590576e166ba56da381d9375cc8ef6f624",
            ),
        ],
    },
];

pub fn find(id: &str) -> Option<&'static StExtension> {
    CATALOG.iter().find(|e| e.id == id)
}

impl StExtension {
    /// The folder SillyTavern keeps it in; its imports are relative to it.
    pub fn folder(&self) -> &'static str {
        self.repo.rsplit('/').next().unwrap_or(self.repo)
    }

    /// Whether an installed extension's hash is that of the pinned files.
    pub fn is(&self, installed: &str) -> bool {
        let files = self.files.iter().map(|(p, h)| (*p, *h));
        rt_store::extensions::files_hash(files) == installed
    }

    /// Checks downloaded files, in the order of `files`, against the pins.
    pub fn check(&self, contents: Vec<Vec<u8>>) -> Result<NewExtension> {
        if contents.len() != self.files.len() {
            return Err(StoreError::Invalid(format!(
                "{} needs {} files, not {}",
                self.name,
                self.files.len(),
                contents.len()
            )));
        }
        let mut files = Vec::with_capacity(contents.len());
        for (&(path, pinned), content) in self.files.iter().zip(contents) {
            let hash = blake3::hash(&content);
            if hash.to_hex().as_str() != pinned {
                return Err(StoreError::Invalid(format!(
                    "{path} of {} is not the file this version of RustyTavern was tested with, \
                     so nothing was installed. Its hash is {hash}, not {pinned}.",
                    self.name
                )));
            }
            files.push((path.to_string(), content));
        }
        Ok(NewExtension {
            id: self.id.into(),
            name: self.name.into(),
            version: self.version.into(),
            description: self.description.into(),
            author: self.author.into(),
            needs: self.needs.iter().map(|n| n.to_string()).collect(),
            code: String::new(),
            server: None,
            every_minutes: None,
            st: Some(StFiles {
                key: self.key.into(),
                files,
            }),
        })
    }
}

/// A tool an extension offers, as it is stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StTool {
    pub name: String,
    #[serde(default)]
    pub label: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub parameters: Map<String, Value>,
}

impl StTool {
    /// The name the model calls, unique in the account. Lowercase, because
    /// its permission is the setting `tool.<name>`.
    pub fn call_name(&self, extension: &str) -> String {
        format!("{extension}_{}", self.name.to_ascii_lowercase())
    }
}

/// Checks a list of tools before it is stored.
pub fn check_tools(tools: &[StTool]) -> Result<()> {
    let refuse = |why: String| Err(StoreError::Invalid(why));
    if tools.len() > MAX_TOOLS {
        return refuse(format!("an extension can offer at most {MAX_TOOLS} tools"));
    }
    for (i, t) in tools.iter().enumerate() {
        let ok = (1..=MAX_TOOL_NAME).contains(&t.name.len())
            && t.name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !ok {
            return refuse(format!(
                "a tool name needs 1 to {MAX_TOOL_NAME} letters, digits, '_' and '-'; got {:?}",
                t.name
            ));
        }
        // Call names are lowercase, see `StTool::call_name`.
        if tools[..i]
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case(&t.name))
        {
            return refuse(format!("there are two tools named {:?}", t.name));
        }
        let size = t.label.len()
            + t.description.len()
            + serde_json::to_string(&t.parameters).map_or(0, |p| p.len());
        if size > MAX_TOOL_BYTES {
            return refuse(format!(
                "the description of a tool can hold at most {} KB",
                MAX_TOOL_BYTES >> 10
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_catalog_is_complete() {
        for e in &CATALOG {
            assert!(
                e.id.starts_with(rt_store::extensions::ST_PREFIX),
                "{}",
                e.id
            );
            assert_eq!(e.commit.len(), 40, "{}", e.id);
            assert!(semver::Version::parse(e.version).is_ok(), "{}", e.id);
            for file in [e.script, e.style] {
                assert!(e.files.iter().any(|f| f.0 == file), "{} {file}", e.id);
            }
            for (path, hash) in e.files {
                assert_eq!(hash.len(), 64, "{} {path}", e.id);
            }
        }
    }

    #[test]
    fn a_file_that_changed_is_refused() {
        let e = find("st-objective").unwrap();
        let err = e.check(vec![b"x".to_vec(); 3]).unwrap_err().to_string();
        assert!(
            err.contains("index.js") && err.contains("nothing was installed"),
            "{err}"
        );
        assert!(e.check(Vec::new()).is_err());
    }

    #[test]
    fn tools_are_checked() {
        let tool = |name: &str| StTool {
            name: name.into(),
            label: String::new(),
            description: "Rolls".into(),
            parameters: Map::new(),
        };
        check_tools(&[tool("RollTheDice"), tool("a-b_c")]).unwrap();
        assert!(check_tools(&[tool("a"), tool("A")]).is_err());
        assert!(check_tools(&[tool("a b")]).is_err());
        assert!(check_tools(&[tool("")]).is_err());
        assert!(check_tools(&vec![tool("a"); 17]).is_err());
        let mut big = tool("a");
        big.parameters
            .insert("x".into(), json!("x".repeat(MAX_TOOL_BYTES)));
        assert!(check_tools(&[big]).is_err());
    }
}
