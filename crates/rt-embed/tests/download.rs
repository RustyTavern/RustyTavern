// SPDX-License-Identifier: AGPL-3.0-or-later

//! Model files are only kept when they match their pinned hash.

use axum::Router;
use axum::routing::get;
use rt_embed::download::{ModelFile, client, ensure};

const BODY: &[u8] = b"weights";
/// Some other file's hash.
const WRONG_HASH: &str = "8b3a3bcf3a1a0b2a1f4f2c3e7b8e0c7a1f2b3c4d5e6f708192a3b4c5d6e7f809";

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

async fn serve() -> url::Url {
    let app = Router::new().route("/repo/w.bin", get(|| async { BODY }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/repo/", l.local_addr().unwrap())).unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    base
}

#[tokio::test]
async fn files_are_kept_only_when_they_match() {
    let base = serve().await;
    let dir = tempfile::tempdir().unwrap();
    let c = client().unwrap();
    let good_hash: &'static str = Box::leak(sha(BODY).into_boxed_str());
    assert_ne!(good_hash, WRONG_HASH);

    let wrong = ModelFile {
        path: "w.bin",
        sha256: WRONG_HASH,
        size: BODY.len() as u64,
    };
    let e = ensure(&c, &base, dir.path(), &wrong).await.unwrap_err();
    assert!(e.to_string().contains("pinned hash"), "{e}");
    assert!(
        std::fs::read_dir(dir.path()).unwrap().next().is_none(),
        "nothing is left behind"
    );

    let short = ModelFile {
        path: "w.bin",
        sha256: good_hash,
        size: 3,
    };
    let e = ensure(&c, &base, dir.path(), &short).await.unwrap_err();
    assert!(e.to_string().contains("larger"), "{e}");

    let good = ModelFile {
        path: "w.bin",
        sha256: good_hash,
        size: BODY.len() as u64,
    };
    let p = ensure(&c, &base, dir.path(), &good).await.unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), BODY);

    // A damaged local copy of the right size is fetched again.
    std::fs::write(&p, b"WEIGHTS").unwrap();
    ensure(&c, &base, dir.path(), &good).await.unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), BODY);
}
