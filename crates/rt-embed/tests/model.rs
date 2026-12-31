// SPDX-License-Identifier: AGPL-3.0-or-later

//! The real model, downloaded once into `target/models` (about 130 MB).
//! Off by default; run with `RT_EMBED_LIVE=1`.

use rt_embed::{BGE_SMALL, Builtin, cosine};

fn live() -> Option<std::path::PathBuf> {
    std::env::var_os("RT_EMBED_LIVE")?;
    Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/models"))
}

/// One test at a time downloads: the others find the files.
static DOWNLOAD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn fetch(dir: &std::path::Path) -> Builtin {
    let _one = DOWNLOAD.lock().await;
    Builtin::fetch(BGE_SMALL, dir).await.unwrap()
}

#[tokio::test]
async fn the_builtin_model_groups_similar_tags() {
    let Some(dir) = live() else {
        eprintln!("skipped: set RT_EMBED_LIVE=1 to download and run the model");
        return;
    };
    let m = fetch(&dir).await;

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

/// #994: only the start of a long text had an effect on its vector.
#[tokio::test]
async fn the_pieces_of_a_long_text_reach_its_end() {
    let Some(dir) = live() else {
        eprintln!("skipped: set RT_EMBED_LIVE=1 to download and run the model");
        return;
    };
    let m = fetch(&dir).await;
    let start = "They walked along the river for hours and talked about the weather. ".repeat(12);
    let texts = [
        format!("{start}Then she gave him a silver locket."),
        format!("{start}Then the dragon burned the castle."),
    ];
    let asked = "a necklace as a present";
    let best = |text: &str| {
        let pieces: Vec<&str> = m.split(text).into_iter().map(|r| &text[r]).collect();
        assert!(pieces.len() > 1);
        assert!(
            pieces.iter().all(|p| p.split(' ').count() > 40),
            "{pieces:?}"
        );
        let v = m.embed(&pieces).unwrap();
        let q = m.embed(&[asked]).unwrap();
        v.iter().map(|v| cosine(v, &q[0])).fold(0.0, f32::max)
    };
    let whole = m.embed(&[&texts[0], &texts[1]]).unwrap();
    assert_eq!(whole[0], whole[1], "the whole text is cut");
    let (locket, dragon) = (best(&texts[0]), best(&texts[1]));
    assert!(locket > dragon + 0.02, "{locket} vs {dragon}");
}
