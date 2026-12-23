#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Memory of llama.cpp, mistral.rs and Candle on the same GGUF file (Linux).

Usage: measure.py <llama|mistralrs|candle> <model.gguf> <tokenizer.json> <out.jsonl>
       [--label L] [--ctx 4096] [--prompts 512,2048] [--n 32] [--limit MiB]
       [-- engine args]

Programs come from LLAMA_SERVER, MISTRALRS and CANDLE_MEMORY. Memory is read
from /proc/<pid>/status, from outside, for the one process each engine runs in:
  anon = RssAnon, memory only this process has (cannot be dropped, only swapped)
  file = RssFile, pages of files it has mapped (the kernel can drop them)
Each phase is sampled every 20 ms for its peaks, then read again when idle.
All sizes are MiB. --limit runs the engine in a cgroup (v1, needs root) with a
hard memory limit, after dropping the model from the page cache so that its
pages count against the limit.
"""
import argparse, json, os, random, socket, subprocess, sys, threading, time
import urllib.request
from tokenizers import Tokenizer

WORDS = ("the old tavern keeper poured another cup while rain fell on dark "
         "roof tiles and a quiet stranger near the fire told stories about "
         "distant roads broken bridges silver rivers hungry wolves lost maps "
         "winter markets and ships that never came home").split()


def status(pid):
    out = {}
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            k, _, v = line.partition(":")
            if k in ("RssAnon", "RssFile"):
                out[k] = int(v.split()[0]) / 1024
    return out["RssAnon"], out["RssFile"]


class Peak:
    def __init__(self, pid):
        self.pid, self.anon, self.total, self.stop = pid, 0, 0, False

    def run(self):
        while not self.stop:
            try:
                a, f = status(self.pid)
            except (OSError, KeyError):
                return
            self.anon, self.total = max(self.anon, a), max(self.total, a + f)
            time.sleep(0.02)

    def __enter__(self):
        self.t = threading.Thread(target=self.run)
        self.t.start()
        return self

    def __exit__(self, *_):
        self.stop = True
        self.t.join()


def make_prompt(tok, n, seed):
    """Different text per seed, n tokens long, same ids for every engine."""
    rnd = random.Random(seed)
    text = " ".join(rnd.choice(WORDS) for _ in range(2 * n))
    ids = tok.encode(text, add_special_tokens=False).ids[:n]
    text = tok.decode(ids)
    return text, ids


def post(url, body):
    req = urllib.request.Request(url, json.dumps(body).encode(),
                                 {"Content-Type": "application/json"})
    # Loopback only: ignore any proxy in the environment.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(req, timeout=3600) as r:
        return json.load(r)


def main():
    argv = sys.argv[1:]
    extra = []
    if "--" in argv:
        i = argv.index("--")
        argv, extra = argv[:i], argv[i + 1:]
    p = argparse.ArgumentParser()
    p.add_argument("engine")
    p.add_argument("model")
    p.add_argument("tokenizer")
    p.add_argument("out")
    p.add_argument("--label", default="default")
    p.add_argument("--ctx", type=int, default=4096)
    p.add_argument("--prompts", default="512,2048")
    p.add_argument("--n", type=int, default=32)
    p.add_argument("--limit", type=int)
    a = p.parse_args(argv)
    tok = Tokenizer.from_file(a.tokenizer)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    model = os.path.abspath(a.model)
    stdin = None
    if a.engine == "llama":
        cmd = [os.environ["LLAMA_SERVER"], "-m", model, "--host", "127.0.0.1",
               "--port", str(port), "--ctx-size", str(a.ctx), "--parallel", "1",
               "--offline", "--no-ui"]
    elif a.engine == "mistralrs":
        cmd = [os.environ["MISTRALRS"], "serve", "--host", "127.0.0.1",
               "--port", str(port), "--cpu", "--format", "gguf",
               "-m", os.path.dirname(model), "-f", os.path.basename(model),
               "--max-seq-len", str(a.ctx)]
    else:
        cmd = [os.environ["CANDLE_MEMORY"], model]
        stdin = subprocess.PIPE
    log = open(a.out + f".{a.engine}.{a.label}.log", "w")
    group = f"/sys/fs/cgroup/memory/rt-spike-{os.getpid()}"

    def join():
        with open(f"{group}/cgroup.procs", "w") as f:
            f.write(str(os.getpid()))

    if a.limit:
        os.mkdir(group)
        with open(f"{group}/memory.limit_in_bytes", "w") as f:
            f.write(str(a.limit << 20))
        fd = os.open(model, os.O_RDONLY)
        os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        os.close(fd)
    start = time.time()
    proc = subprocess.Popen(cmd + extra, stdin=stdin, text=True, stderr=log,
                            stdout=subprocess.PIPE if stdin else log,
                            preexec_fn=join if a.limit else None)

    def record(phase, peak, **more):
        time.sleep(1)
        anon, file = status(proc.pid)
        row = {"engine": a.engine, "label": a.label, "ctx": a.ctx,
               "limit": a.limit,
               "model": os.path.basename(model), "phase": phase,
               "anon": round(anon), "file": round(file),
               "peak_anon": round(peak.anon), "peak_total": round(peak.total),
               **more}
        print(json.dumps(row), flush=True)
        with open(a.out, "a") as f:
            f.write(json.dumps(row) + "\n")

    try:
        with Peak(proc.pid) as peak:
            if stdin:
                assert proc.stdout.readline().strip() == "ready"
            else:
                while True:
                    if proc.poll() is not None:
                        raise SystemExit(f"engine ended: {log.name}")
                    try:
                        opener = urllib.request.build_opener(
                            urllib.request.ProxyHandler({}))
                        opener.open(f"http://127.0.0.1:{port}/health", timeout=2)
                        break
                    except OSError as e:
                        # llama-server answers 503 while it loads.
                        if getattr(e, "code", None) == 404:
                            break
                        time.sleep(0.05)
        record("load", peak, seconds=round(time.time() - start, 1))
        for i, n in enumerate(int(x) for x in a.prompts.split(",")):
            text, ids = make_prompt(tok, n, i)
            t = time.time()
            with Peak(proc.pid) as peak:
                if a.engine == "llama":
                    r = post(f"http://127.0.0.1:{port}/completion", {
                        "prompt": ids, "n_predict": a.n, "temperature": 0,
                        "ignore_eos": True})
                    more = {"prompt_tokens": r["tokens_evaluated"],
                            "prompt_tps": r["timings"]["prompt_per_second"],
                            "gen_tps": r["timings"]["predicted_per_second"],
                            "text": r["content"]}
                elif a.engine == "mistralrs":
                    r = post(f"http://127.0.0.1:{port}/v1/completions", {
                        "model": "default", "prompt": text, "temperature": 0,
                        "max_tokens": a.n})
                    u = r["usage"]
                    more = {"prompt_tokens": u["prompt_tokens"],
                            "gen_tokens": u["completion_tokens"],
                            "prompt_tps": u["avg_prompt_tok_per_sec"],
                            "gen_tps": u["avg_compl_tok_per_sec"],
                            "text": r["choices"][0]["text"]}
                else:
                    proc.stdin.write(json.dumps(
                        {"tokens": ids, "n": a.n, "chunk": 512}) + "\n")
                    proc.stdin.flush()
                    r = json.loads(proc.stdout.readline())
                    more = {"prompt_tokens": n, "prompt_tps": n / r["prompt_s"],
                            "gen_tps": (a.n - 1) / r["gen_s"],
                            "text": tok.decode(r["tokens"])}
            for k in ("prompt_tps", "gen_tps"):
                more[k] = round(more[k], 1)
            record(f"chat{i + 1}", peak, seconds=round(time.time() - t, 1), **more)
    except (Exception, SystemExit):
        # Killed by the limit (or a bug): keep what the engine did, say so.
        time.sleep(1)
        if proc.poll() is None:
            raise
        row = {"engine": a.engine, "label": a.label, "limit": a.limit,
               "model": os.path.basename(model), "phase": "died",
               "exit": proc.returncode}
        print(json.dumps(row), flush=True)
        with open(a.out, "a") as f:
            f.write(json.dumps(row) + "\n")
    finally:
        proc.terminate()
        proc.wait()
        if a.limit:
            os.rmdir(group)


main()
