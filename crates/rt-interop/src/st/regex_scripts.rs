// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern regex scripts (PRM-07).
//!
//! Global scripts live in `settings.json` under `extension_settings.regex`;
//! a character's scripts are embedded in its card. Each script becomes one
//! `regex_script.<id>` settings key, so two tabs editing different scripts
//! never overwrite each other. A key that already exists is left as it is,
//! so importing again adds only new scripts.

use rt_core::settings::Scope;
use rt_prompt::scripts::{self, Keyed};
use rt_store::rusqlite::Connection;
use rt_store::{Durability, Store, settings};
use serde_json::{Value, json};

use super::{ImportError, Report, Skipped, StFolder};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    pub imported: usize,
    pub unchanged: usize,
}

/// Saves scripts into one scope after the ones already there, keeping
/// their relative order. Existing keys are never replaced.
pub fn store_scripts(
    conn: &Connection,
    user_id: i64,
    scope: Scope,
    list: &[Keyed],
) -> rt_store::Result<Stored> {
    let existing = settings::scope(conn, user_id, scope)?;
    let mut order = existing
        .iter()
        .filter(|(k, _)| k.starts_with(scripts::KEY_PREFIX))
        .filter_map(|(_, e)| e.value.get("order").and_then(Value::as_i64))
        .max()
        .map_or(0, |m| m + 1);
    let mut out = Stored::default();
    for k in list {
        if existing.contains_key(&k.key) {
            out.unchanged += 1;
            continue;
        }
        let mut s = k.script.clone();
        s.order = order;
        order += 1;
        settings::set(conn, user_id, scope, &k.key, Some(&json!(s)), 0)?;
        out.imported += 1;
    }
    Ok(out)
}

/// Reads one script, a list of scripts, or a whole SillyTavern settings
/// file, as a user might pick any of them in the import box.
pub fn parse_any(v: &Value) -> (Vec<Keyed>, Vec<String>) {
    if let Some(list) = v.as_array() {
        return scripts::from_st_list(list, "st");
    }
    if let Some(list) = v
        .pointer("/extension_settings/regex")
        .and_then(Value::as_array)
    {
        return scripts::from_st_list(list, "st");
    }
    if v.get("findRegex").is_some() {
        return scripts::from_st_list(std::slice::from_ref(v), "st");
    }
    (
        Vec::new(),
        vec!["this is not a SillyTavern regex script, a list of them, or settings.json".into()],
    )
}

/// `import-st`: the global scripts from `settings.json`.
pub async fn import_regex_scripts(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let Ok(bytes) = std::fs::read(folder.root().join("settings.json")) else {
        return Ok(());
    };
    let Ok(settings) = serde_json::from_slice::<Value>(&bytes) else {
        // read_tags already reported the broken file.
        return Ok(());
    };
    let Some(list) = settings
        .pointer("/extension_settings/regex")
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    let (parsed, skipped) = scripts::from_st_list(list, "st");
    let stored = store
        .write(Durability::Full, move |tx| {
            store_scripts(tx, user_id, Scope::User, &parsed)
        })
        .await?;
    report.regex_scripts.imported += stored.imported;
    report.regex_scripts.unchanged += stored.unchanged;
    for reason in skipped {
        report.notes.push(Skipped {
            path: "settings.json (regex scripts)".into(),
            reason,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_shape_parses() {
        let one = json!({"id": "a", "findRegex": "/x/g", "placement": [1]});
        assert_eq!(parse_any(&one).0.len(), 1);
        assert_eq!(
            parse_any(&json!([one, {"id": "b", "findRegex": "y"}]))
                .0
                .len(),
            2
        );
        let settings = json!({"extension_settings": {"regex": [one]}});
        assert_eq!(parse_any(&settings).0[0].key, "regex_script.a");
        let (none, why) = parse_any(&json!({"name": "x"}));
        assert!(none.is_empty());
        assert_eq!(why.len(), 1);
    }
}
