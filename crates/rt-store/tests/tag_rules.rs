// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merges and deletes are saved as rules and applied to later imports.

use rt_store::library;
use rt_store::rusqlite::Connection;
use rt_store::tag_rules::{self, Index, Resolved};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};

fn tags_of(c: &Connection, character: i64) -> Vec<String> {
    library::character_tags(c, character).unwrap()
}

fn live_tags_of(c: &Connection, character: i64) -> Vec<String> {
    let mut st = c
        .prepare(
            "SELECT t.name FROM character_tags ct JOIN tags t ON t.id = ct.tag_id
             WHERE ct.character_id = ?1 AND t.deleted_at IS NULL ORDER BY t.name",
        )
        .unwrap();
    st.query_map([character], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn merges_and_deletes_follow_later_imports() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, |tx| {
            let u = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let blank = |name: &str| {
                library::create_blank(
                    tx,
                    u,
                    serde_json::json!({ "name": name })
                        .as_object()
                        .unwrap()
                        .clone(),
                )
                .map(|(id, _)| id)
            };
            let (a, b) = (blank("A")?, blank("B")?);
            let tag = |n: &str| library::ensure_tag(tx, u, n, false, None, None);
            let (cat, neko, nsfw, kemo) = (
                tag("Cat Girl")?,
                tag("neko")?,
                tag("nsfw")?,
                tag("kemonomimi")?,
            );
            library::tag_character(tx, a, cat)?;
            library::tag_character(tx, b, neko)?;
            library::tag_character(tx, b, nsfw)?;

            // Spelling variants fold onto the existing tag without a rule.
            let idx = Index::load(tx, u)?;
            assert_eq!(idx.resolve("cat-girl"), Resolved::Tag(cat));
            assert_eq!(idx.resolve("CATGIRL"), Resolved::Tag(cat));
            assert_eq!(idx.resolve("dragon"), Resolved::New);

            let m = tag_rules::merge(tx, u, &[neko], cat)?;
            assert_eq!(m.merged, [neko]);
            assert_eq!(m.links_added, 1);
            assert_eq!(live_tags_of(tx, b), ["Cat Girl", "nsfw"]);
            assert_eq!(tag_rules::delete(tx, u, &[nsfw])?, 1);
            assert_eq!(live_tags_of(tx, b), ["Cat Girl"]);
            let idx = Index::load(tx, u)?;
            assert_eq!(idx.resolve("Neko"), Resolved::Tag(cat));
            assert_eq!(idx.resolve("NSFW"), Resolved::Drop);

            // Merging the target on moves the earlier rule along with it.
            tag_rules::merge(tx, u, &[cat], kemo)?;
            let mut idx = Index::load(tx, u)?;
            assert_eq!(idx.resolve("neko"), Resolved::Tag(kemo));
            assert_eq!(idx.resolve("cat girl"), Resolved::Tag(kemo));
            assert_eq!(idx.apply(tx, "nsfw", false, None, None)?, None);
            let dragon = idx.apply(tx, "Dragon", false, None, None)?.unwrap();
            assert_eq!(idx.apply(tx, "dragon", false, None, None)?, Some(dragon));
            assert_eq!(live_tags_of(tx, a), ["kemonomimi"]);

            // Restoring a merged tag brings back its own links; the rule
            // stays until removed.
            trash::restore(tx, u, Kind::Tag, neko)?;
            assert_eq!(live_tags_of(tx, b), ["kemonomimi", "neko"]);
            assert_eq!(tags_of(tx, b).len(), 4, "every link was kept");
            let rules = tag_rules::list(tx, u)?;
            assert_eq!(rules.len(), 3);
            let nsfw_rule = rules.iter().find(|r| r.action == "delete").unwrap().id;
            tag_rules::remove(tx, u, nsfw_rule)?;
            assert_eq!(Index::load(tx, u)?.resolve("nsfw"), Resolved::New);

            // Another user's tags are out of reach.
            let other = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            assert!(tag_rules::merge(tx, other, &[dragon], kemo).is_err());
            Ok(())
        })
        .await
        .unwrap();
}
