# Extension storage

Each extension gets its own storage per user (EXT-10, #190), in the main database, so backups include it. The code is `crates/rt-ext/src/storage.rs`; the rows are in `crates/rt-store/src/ext_storage.rs`.

- **Separate.** Every request works on one extension's data for the signed-in user. `rt_ext::storage::Storage` is bound to both when it is made.
- **Saved first.** A write is on disk before it is answered. It carries an `op_id`, so it can be sent again after a lost connection.
- **Revisions.** Every write names the revision it is based on (`base_rev`, 0 for something new). If the record changed since, the answer is 409 `conflict` with `current_rev`, and nothing is saved. A revision is never used twice, also not after a key is removed and made again.

The routes check who is signed in. They also check, in the same transaction as the read or write, that the user turned the extension on and granted `storage` ([extensions.md](extensions.md)). `GET /api/ext/{name}/storage` is for the user's own pages and answers without that.

## Names

Extensions, collections and keys use 1 to 200 lowercase letters, digits, `_`, `-` and `.`.

## Values

Small state, by key.

| Request | Does |
|---|---|
| `GET /api/ext/{name}/state?prefix=job.` | Values whose key starts with `prefix` (all without it): `{ key: { value, rev } }` |
| `POST /api/ext/{name}/state` | `{ op_id, key, value, base_rev, ttl_secs? }`. `value: null` removes the key. With `ttl_secs` it expires. Returns `{ rev }` |

## Documents

Records to search, in named collections. A document has at least one of `text`, `vector` and `meta` (any JSON).

| Request | Does |
|---|---|
| `POST /api/ext/{name}/docs` | `{ op_id, changes: [{ collection, key, base_rev, doc }] }`, up to 200 changes. All apply or none. `doc` replaces the whole document; `null` removes it. Returns `{ revs }` |
| `GET /api/ext/{name}/docs/{collection}?after=key&limit=50` | A page in key order, without vectors: `{ docs, next }`. Pass `next` as `after` until it is `null` |
| `GET /api/ext/{name}/docs/{collection}/{key}` | One document with its vector |
| `POST /api/ext/{name}/search/{collection}` | `{ text }` or `{ vector }`, with `limit` up to 50. Best match first: `[{ key, rev, meta, snippet, score }]` |

- **By words:** words match from their start, `"quoted text"` matches as a phrase, `-word` leaves documents out. Chinese, Japanese and Korean text is found only from the start of an unbroken run of characters.
- **By vector:** results are ordered by cosine similarity (`score`). The extension makes its own vectors. Only vectors of the same length are compared, so after a change of model the documents can be replaced step by step.

## Size limit

64 MB per extension and user, counting content, names and 100 bytes per record. A write that would go over it gets 507 `storage_full` and changes nothing; writes that make the data smaller always work. `GET /api/ext/{name}/storage` returns the size and the limit.

| One | At most |
|---|---|
| Value, or text of a document | 1 MB |
| `meta` | 64 KB |
| Vector | 4,096 numbers |
| Batch of document changes | 8 MB |
| Search text | 1 KB |

With storage full (35,600 documents with 384-number vectors), a search took about 40 ms by vector and 120 to 300 ms by words in a release build on a 4-core cloud machine. At most two searches run at once on the server, so an extension that searches in a loop does not hold up chats.

## Uninstalling and the trash

`rt_store::ext_storage::uninstall` moves the extension's data to the trash for every user. One user's data goes there through `POST /api/trash/delete` with kind `extension_data` and the `id` and `rev` from `GET /api/ext/{name}/storage`. It stays restorable for 30 days.

An extension that is installed again starts empty. Restoring its old data works while the new storage is empty; otherwise the restore is refused, because the two are never merged.

## Events

Other tabs and devices get `ext_state` and `ext_docs` events with the keys and new revisions (0 for a removal). They do not contain the data, so a client reads it again.
