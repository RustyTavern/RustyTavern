// SPDX-License-Identifier: AGPL-3.0-or-later

//! The real model, downloaded once into `target/models` (about 130 MB).
//! Off by default; run with `RT_EMBED_LIVE=1`.

use rt_embed::{BGE_SMALL, Builtin, cosine};

fn live() -> Option<std::path::PathBuf> {
    std::env::var_os("RT_EMBED_LIVE")?;
    Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/models"))
}

#[tokio::test]
async fn the_builtin_model_groups_similar_tags() {
    let Some(dir) = live() else {
        eprintln!("skipped: set RT_EMBED_LIVE=1 to download and run the model");
        return;
    };
    let m = Builtin::fetch(BGE_SMALL, &dir).await.unwrap();

    // The hand-written tokenizer matches the reference one.
    let tokenizer_json = rt_embed::download::ensure(
        &rt_embed::download::client().unwrap(),
        &url::Url::parse(BGE_SMALL.base).unwrap(),
        &dir.join(BGE_SMALL.id),
        &rt_embed::download::ModelFile {
            path: "tokenizer.json",
            sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
            size: 711_396,
        },
    )
    .await
    .unwrap();
    {
        let reference = tokenizers::from_file(tokenizer_json).unwrap();
        let wp = rt_embed::wordpiece::WordPiece::from_vocab(
            &std::fs::read_to_string(dir.join(BGE_SMALL.id).join("vocab.txt")).unwrap(),
        )
        .unwrap();
        for t in [
            "Cat-girl",
            "SFW",
            "Fantasy / Medieval",
            "Café crème",
            "OC (original)",
            "yandere!!",
            "東方 Project",
            "multiple   spaces\tand\nlines",
            "non-human",
            "élan's 3D",
        ] {
            let want = reference
                .encode(t, &tokenizers::EncodeOptions::default())
                .wait()
                .unwrap();
            assert_eq!(wp.encode(t, 512), want[0].ids(), "{t}");
        }
    }

    let tags = [
        "catgirl",
        "cat girl",
        "neko",
        "spaceship",
        "sci-fi",
        "science fiction",
    ];
    let v = tokio::task::spawn_blocking(move || m.embed(&tags).unwrap())
        .await
        .unwrap();
    assert_eq!(v[0].len(), 384);
    let sim = |a: usize, b: usize| cosine(&v[a], &v[b]);
    assert!(
        sim(0, 1) > sim(0, 3),
        "catgirl ~ cat girl: {} vs {}",
        sim(0, 1),
        sim(0, 3)
    );
    assert!(
        sim(4, 5) > sim(4, 0),
        "sci-fi ~ science fiction: {} vs {}",
        sim(4, 5),
        sim(4, 0)
    );
}
