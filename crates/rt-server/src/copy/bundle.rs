// SPDX-License-Identifier: AGPL-3.0-or-later

//! The file a copy travels in: a zip with `bundle.json` (what it is),
//! `records.json` and one `blobs/<hash>` per image or card file. The same bytes are
//! saved as a file or sent straight to the other server.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

use axum::body::{Body, Bytes};
use rt_store::blobs::BlobHash;
use rt_store::copy::{Pick, Plan, Records, assign_uids, damaged, gather, plan, server_id};
use rt_store::{Durability, Store};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{ApiError, ApiResult};

const FORMAT: &str = "rustytavern.copy";
/// Raised when an older RustyTavern could not read the file any more.
const VERSION: u32 = 2;
/// For a copy without messages that only some members hear. A server from
/// before those would show them to everybody, so it must refuse the others.
const VERSION_ALL_HEAR: u32 = 1;
/// Largest `records.json` read, so a tiny file cannot unpack to fill the
/// memory. Half a million messages stay well below it.
const MAX_RECORDS: u64 = 512 << 20;
const MAX_MANIFEST: u64 = 64 << 10;
/// Largest image, the same as for a card file.
const MAX_IMAGE: u64 = crate::characters::MAX_CARD_BYTES as u64;
/// Largest file of a CHARX card: all of one card together stay below it.
const MAX_CARD_FILE: u64 = rt_core::card::MAX_CHARX_TOTAL;
const CHUNK: usize = 64 << 10;

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    /// The RustyTavern version that made it.
    app: String,
    /// The server it came from.
    server: String,
}

/// Works out the copy and streams it. A reader that stops reading ends the
/// work; an error ends the stream early, which the reader notices because
/// a zip's index is at its end.
pub async fn stream(store: &Store, user_id: i64, pick: Pick) -> ApiResult<Body> {
    let plan = store.read(move |c| plan(c, user_id, &pick)).await?;
    let (plan, records, server) = collect(store, user_id, plan).await?;
    let blobs = store.blobs();
    let (tx, rx) = mpsc::channel::<io::Result<Bytes>>(4);
    tokio::task::spawn_blocking(move || {
        let out = BufWriter::with_capacity(CHUNK, ChannelWriter(tx.clone()));
        let done = write(out, &records, server, &plan, |hash| {
            let Ok(hash) = hash.parse::<BlobHash>() else {
                return Ok(None);
            };
            blobs.get_verified(&hash).map_err(io::Error::other)
        });
        if let Err(e) = done
            && tx
                .blocking_send(Err(io::Error::other(e.to_string())))
                .is_ok()
        {
            tracing::warn!(error = %e, "a copy to another server broke off");
        }
    });
    Ok(Body::from_stream(futures_util::stream::unfold(
        rx,
        |mut rx| async move { rx.recv().await.map(|chunk| (chunk, rx)) },
    )))
}

async fn collect(store: &Store, user_id: i64, plan: Plan) -> ApiResult<(Plan, Records, String)> {
    // Giving records their ids is bookkeeping, not a change to back up.
    let plan = store
        .write_housekeeping(Durability::Full, move |tx| {
            assign_uids(tx, user_id, &plan)?;
            Ok(plan)
        })
        .await?;
    Ok(store
        .read(move |c| {
            let records = gather(c, user_id, &plan)?;
            Ok((plan, records, server_id(c)?))
        })
        .await?)
}

struct ChannelWriter(mpsc::Sender<io::Result<Bytes>>);

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .blocking_send(Ok(Bytes::copy_from_slice(buf)))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write(
    out: impl Write,
    records: &Records,
    server: String,
    plan: &Plan,
    mut image: impl FnMut(&str) -> io::Result<Option<Vec<u8>>>,
) -> io::Result<()> {
    let mut zip = ZipWriter::new_stream(out);
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    // Images are compressed already.
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("bundle.json", packed)?;
    serde_json::to_writer(
        &mut zip,
        &Manifest {
            format: FORMAT.into(),
            version: if records.has_private() {
                VERSION
            } else {
                VERSION_ALL_HEAR
            },
            app: rt_core::VERSION.into(),
            server,
        },
    )?;
    zip.start_file("records.json", packed)?;
    serde_json::to_writer(&mut zip, records)?;
    for (hash, _) in &plan.blobs {
        // One that is gone or damaged here is reported by the receiver.
        if let Some(bytes) = image(hash)? {
            zip.start_file(format!("blobs/{hash}"), stored)?;
            zip.write_all(&bytes)?;
        }
    }
    zip.finish()?.into_inner().flush()
}

/// A copy that was read and checked, with its images and card files in the
/// blob store.
pub struct Received {
    pub server: String,
    pub records: Records,
    pub images: HashMap<String, u64>,
}

/// Reads a copy and stores its images. Nothing uses an image until the
/// records are saved, so one left behind by a copy that then fails is only
/// a file the next try finds in place. `stopped` is asked between images.
pub fn read(store: &Store, path: &Path, stopped: impl Fn() -> bool) -> ApiResult<Option<Received>> {
    let bad = || ApiError::from(damaged());
    let file = File::open(path).map_err(ApiError::internal)?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|_| {
        ApiError::bad_request(
            "This is not a whole RustyTavern copy. Download it again, or make a new one on the \
             other server.",
        )
    })?;
    let manifest: Manifest = {
        let entry = zip.by_name("bundle.json").map_err(|_| {
            ApiError::bad_request(
                "This file is not a RustyTavern copy. Pick one saved on another RustyTavern server.",
            )
        })?;
        serde_json::from_reader(entry.take(MAX_MANIFEST)).map_err(|_| bad())?
    };
    if manifest.format != FORMAT {
        return Err(bad());
    }
    if manifest.version > VERSION {
        return Err(ApiError::bad_request(format!(
            "This copy was made by a newer RustyTavern ({}). Update this one, then try again.",
            manifest.app.chars().take(40).collect::<String>()
        )));
    }
    let records: Records = {
        let entry = zip.by_name("records.json").map_err(|_| bad())?;
        if entry.size() > MAX_RECORDS {
            return Err(ApiError::bad_request(
                "This copy holds too much text for one go. Copy fewer chats at a time.",
            ));
        }
        serde_json::from_reader(BufReader::new(entry.take(MAX_RECORDS))).map_err(|_| bad())?
    };
    let blobs = store.blobs();
    let mut images = HashMap::new();
    let card_files = records.card_files();
    for name in records.images().union(&card_files) {
        if stopped() {
            return Ok(None);
        }
        let largest = if card_files.contains(name) {
            MAX_CARD_FILE
        } else {
            MAX_IMAGE
        };
        let hash: BlobHash = name.parse().map_err(|_| bad())?;
        let mut bytes = Vec::new();
        match zip.by_name(&format!("blobs/{name}")) {
            Ok(entry) => entry
                .take(largest + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| bad())?,
            Err(zip::result::ZipError::FileNotFound) => continue,
            Err(_) => return Err(bad()),
        };
        if bytes.len() as u64 > largest || BlobHash::of(&bytes) != hash {
            return Err(bad());
        }
        let put = blobs.put(&bytes)?;
        images.insert(name.to_string(), put.size);
    }
    Ok(Some(Received {
        server: manifest.server,
        records,
        images,
    }))
}
