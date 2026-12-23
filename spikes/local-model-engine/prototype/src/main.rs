// SPDX-License-Identifier: AGPL-3.0-or-later

//! Throwaway proof for #485 (Linux x64 only): download a pinned llama.cpp
//! server and model, run it as a sidecar, and chat through `rt-gen`.
//!
//! `prototype <dir>` runs the whole scenario; `prototype <dir> hold` starts
//! the engine and waits, so the parent can be killed from outside.
//! `prototype supervise <engine> <args>` is the process in between.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use rt_embed::download::{self, ModelFile};
use rt_gen::{Chunk, Kind, Target, TextRequest};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};

const BUILD: &str = "b13604";
const ENGINE_BASE: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b13604/";
const ENGINE: ModelFile = ModelFile {
    path: "llama-b13604-bin-ubuntu-x64.tar.gz",
    sha256: "67a0d80fd05b0deaaf26825eeae23508dc96aef8083047dd6e8029b0a859fd49",
    size: ENGINE_SIZE,
};
const ENGINE_SIZE: u64 = 24796188;
// Apache-2.0.
const MODEL_BASE: &str = "https://huggingface.co/HuggingFaceTB/SmolLM2-360M-Instruct-GGUF/resolve/593b5a2e04c8f3e4ee880263f93e0bd2901ad47f/";
const MODEL: ModelFile = ModelFile {
    path: "smollm2-360m-instruct-q8_0.gguf",
    sha256: "48ab3034d0dd401fbc721eb1df3217902fee7dab9078992d66431f09b7750201",
    size: 386_404_992,
};

struct Engine {
    supervisor: Child,
    engine_pid: u32,
    target: Target,
}

/// Sits between the server and the engine. The server holds the other end
/// of stdin, so when it goes away for any reason, SIGKILL included, stdin
/// ends and the engine is stopped. Needs no unsafe and no platform calls.
async fn supervise(args: &[String]) -> Result<()> {
    let mut child = Command::new(&args[0])
        .args(&args[1..])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    println!("engine-pid {}", child.id().context("engine already gone")?);
    let mut stdin = tokio::io::stdin();
    let mut buf = [0u8; 64];
    tokio::select! {
        status = child.wait() => std::process::exit(status?.code().unwrap_or(1)),
        _ = async { while !matches!(stdin.read(&mut buf).await, Ok(0) | Err(_)) {} } => {
            child.kill().await?;
        }
    }
    // Tokio's stdin reader thread would otherwise hold the process open.
    std::process::exit(0)
}

fn random_key() -> Result<String> {
    let mut b = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

async fn start(server: &Path, model: &Path) -> Result<Engine> {
    let key = random_key()?;
    let mut supervisor = Command::new(std::env::current_exe()?)
        .arg("supervise")
        .arg(server)
        .arg("--model")
        .arg(model)
        // Port 0: the engine binds a free port itself and prints it, so
        // there is no gap in which another program can take it.
        .args(["--host", "127.0.0.1", "--port", "0", "--ctx-size", "4096"])
        .args(["--parallel", "1", "--offline", "--no-ui"])
        // In the environment, because arguments show in process lists.
        .env("LLAMA_API_KEY", &key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut out = BufReader::new(supervisor.stdout.take().unwrap()).lines();
    let mut err = BufReader::new(supervisor.stderr.take().unwrap()).lines();
    let ready = async {
        let (mut pid, mut port) = (None, None);
        while pid.is_none() || port.is_none() {
            let line = tokio::select! {
                Ok(Some(l)) = out.next_line() => l,
                Ok(Some(l)) = err.next_line() => l,
                else => bail!("the engine ended before it was ready"),
            };
            if let Some(p) = line.strip_prefix("engine-pid ") {
                pid = Some(p.parse()?);
            } else if let Some((_, p)) = line.split_once("listening on http://") {
                let port_text = p.rsplit(':').next().unwrap_or_default();
                port = Some(port_text.trim().parse::<u16>()?);
            }
        }
        Ok((pid.unwrap(), port.unwrap()))
    };
    let (engine_pid, port) = tokio::time::timeout(Duration::from_secs(60), ready).await??;
    // Keep reading, or a full pipe would block the engine.
    tokio::spawn(async move { while let Ok(Some(_)) = out.next_line().await {} });
    tokio::spawn(async move { while let Ok(Some(_)) = err.next_line().await {} });
    let url = url::Url::parse(&format!("http://127.0.0.1:{port}/"))?;
    Ok(Engine {
        supervisor,
        engine_pid,
        target: Target::new(download::client()?, &url, Some(key)),
    })
}

fn request(question: &str, max_tokens: u32) -> TextRequest {
    let samplers = json!({
        "temperature": 0.7, "min_p": 0.05, "rep_pen": 1.05, "seed": 7,
        "dry_multiplier": 0.8, "xtc_probability": 0.2, "xtc_threshold": 0.1,
    });
    TextRequest {
        prompt: format!("<|im_start|>user\n{question}<|im_end|>\n<|im_start|>assistant\n"),
        max_tokens,
        context_length: 4096,
        samplers: samplers.as_object().unwrap().clone(),
        stop: vec!["<|im_end|>".into()],
        ..TextRequest::default()
    }
}

async fn ask(t: &Target, question: &str) -> Result<()> {
    let begin = Instant::now();
    let mut s = rt_gen::stream(t, Kind::Llamacpp, &request(question, 80)).await?;
    let (mut text, mut chunks, mut first) = (String::new(), 0u32, None);
    while let Some(c) = s.next().await {
        if let Chunk::Text(t) = c? {
            first.get_or_insert_with(|| begin.elapsed());
            chunks += 1;
            text.push_str(&t);
        }
    }
    ensure!(!text.trim().is_empty(), "the reply was empty");
    let first = first.unwrap_or_default();
    let rate = f64::from(chunks) / (begin.elapsed() - first).as_secs_f64();
    println!("  reply: {:?}", text.trim());
    println!("  first token {first:.0?}, {chunks} chunks, {rate:.0} per second");
    Ok(())
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}/exe")).read_link().is_ok()
}

async fn install(dir: &Path) -> Result<(PathBuf, PathBuf)> {
    let client = download::client()?;
    let (engine_url, model_url) = (ENGINE_BASE.parse()?, MODEL_BASE.parse()?);
    let (archive, model) = tokio::try_join!(
        download::ensure(&client, &engine_url, dir, &ENGINE),
        download::ensure(&client, &model_url, dir, &MODEL),
    )?;
    let server = dir.join(format!("llama-{BUILD}/llama-server"));
    if !server.exists() {
        let mut tar = Command::new("tar");
        tar.arg("xzf").arg(&archive).arg("-C").arg(dir);
        ensure!(tar.status().await?.success(), "could not unpack the engine");
    }
    Ok((server, model))
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("supervise") {
        return supervise(&args[1..]).await;
    }
    let dir = PathBuf::from(args.first().context("usage: prototype <dir> [hold]")?);

    let begin = Instant::now();
    let (server, model) = install(&dir).await?;
    println!(
        "1. engine and model ready, hashes match ({:.1?})",
        begin.elapsed()
    );

    let begin = Instant::now();
    let mut e = start(&server, &model).await?;
    println!(
        "2. engine up on {} ({:.1?})",
        e.target.base,
        begin.elapsed()
    );
    if args.get(1).map(String::as_str) == Some("hold") {
        println!("engine {}", e.engine_pid);
        std::future::pending::<()>().await;
    }

    let caps = rt_gen::detect(&e.target, None).await?;
    ensure!(caps.kind == Kind::Llamacpp, "detected as {:?}", caps.kind);
    println!("3. detected: {caps:?}");
    ask(&e.target, "What is a tavern? Answer in one sentence.").await?;

    let open = Target::new(e.target.client.clone(), &e.target.base, None);
    let refused = rt_gen::stream(&open, Kind::Llamacpp, &request("Hi", 4)).await;
    let refused = refused
        .err()
        .context("a request without the key was answered")?;
    println!("4. without the key: {refused}");

    let mut s = rt_gen::stream(
        &e.target,
        Kind::Llamacpp,
        &request("Tell a long story.", 1000),
    )
    .await?;
    let (mut got, mut error) = (0, None);
    while let Some(c) = s.next().await {
        match c {
            Ok(_) => got += 1,
            Err(x) => {
                error = Some(x);
                break;
            }
        }
        if got == 10 {
            let pid = e.engine_pid.to_string();
            Command::new("kill").args(["-9", &pid]).status().await?;
        }
    }
    let status = tokio::time::timeout(Duration::from_secs(5), e.supervisor.wait()).await??;
    println!("5. engine killed mid-reply: {got} chunks kept, error {error:?}, {status}");
    e = start(&server, &model).await?;
    println!("   restarted on {}", e.target.base);
    ask(&e.target, "Name one drink served in a tavern.").await?;

    drop(e.supervisor.stdin.take());
    e.supervisor.wait().await?;
    ensure!(!alive(e.engine_pid), "the engine outlived its supervisor");
    println!("6. stopped by closing stdin; engine is gone");
    Ok(())
}
