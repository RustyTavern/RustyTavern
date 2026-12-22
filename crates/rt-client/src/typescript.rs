// SPDX-License-Identifier: AGPL-3.0-or-later

//! Keeps `web/src/lib/api/types.gen.ts` in step with [`crate::api`].
//!
//! Each area file in `api/` lists its own types. The test fails when the
//! file is out of date. To regenerate it, run
//! `RT_BLESS=1 cargo test -p rt-client typescript`.

use std::path::PathBuf;

use ts_rs::Config;

use crate::api;
use crate::tabs::{Pane, TabSet, TabTarget};

macro_rules! decls {
    ($cfg:expr; $($t:ty),* $(,)?) => {
        vec![$(<$t as ts_rs::TS>::decl($cfg)),*]
    };
}
pub(crate) use decls;

fn render() -> String {
    // Ids and revisions fit in a JavaScript number (2^53).
    let cfg = Config::new().with_large_int("number");
    let mut decls = api::all_decls(&cfg);
    decls.extend(decls![&cfg; TabTarget, Pane, TabSet]);
    let mut out = String::from(
        "// SPDX-License-Identifier: AGPL-3.0-or-later\n\
         // Generated from crates/rt-client/src/api/. Do not edit by hand:\n\
         // run `RT_BLESS=1 cargo test -p rt-client typescript` instead.\n\n\
         export type Scope = string;\n",
    );
    for d in decls {
        out.push('\n');
        out.push_str("export ");
        out.push_str(&d);
        out.push('\n');
    }
    out
}

#[test]
fn typescript_types_are_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/src/lib/api/types.gen.ts");
    let want = render();
    if std::env::var_os("RT_BLESS").is_some() {
        std::fs::write(&path, &want).expect("write types.gen.ts");
        return;
    }
    let have = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        have == want,
        "web/src/lib/api/types.gen.ts is out of date; run `RT_BLESS=1 cargo test -p rt-client typescript`"
    );
}
