#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Prompt reuse and speculative decoding in llama-server. Throwaway spike.

server-bench.py cache <llama-server> <model.gguf>
server-bench.py draft <llama-server> <model.gguf> <small-model.gguf>
"""
import json
import random
import subprocess
import sys
import time
import urllib.request

WORDS = ("the innkeeper river lantern old soldier rain market whisper copper door letter winter road "
         "quiet song captain harbor knife bread cloak tower garden silver promise").split()
PORT = 9101


def start(binary, model, args):
    command = [binary, "-m", model, "--port", str(PORT), "-c", "8192", "-np", "1", "-t", "4", "-ngl", "0", *args]
    process = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(300):
        if process.poll() is not None:
            sys.exit(f"llama-server stopped: {' '.join(command)}")
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{PORT}/health", timeout=1)
            return process
        except OSError:
            time.sleep(0.2)
    process.terminate()
    sys.exit("llama-server did not start in a minute")


def complete(label, prompt, tokens=16, temperature=0.0):
    body = {"prompt": prompt, "n_predict": tokens, "temperature": temperature, "seed": 1,
            "cache_prompt": True, "ignore_eos": True}
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}/completion", json.dumps(body).encode(),
                                     {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=300) as response:
        reply = json.load(response)
    t = reply["timings"]
    drafted = f", {t['draft_n_accepted']} of {t['draft_n']} guesses kept" if t.get("draft_n") else ""
    print(f"  {label:30} read {t['prompt_n']:5} tokens in {t['prompt_ms'] / 1000:6.2f} s, "
          f"reply {t['predicted_per_second']:5.1f} t/s{drafted}", flush=True)
    return reply["content"]


def cache(binary, model):
    rng = random.Random(1)
    text = lambda n: " ".join(rng.choice(WORDS) for _ in range(n)) + ".\n"
    card, lore, other_lore = "Card: " + text(250), "Lore: " + text(60), "Lore: " + text(60)
    history = [("User: " if i % 2 else "Mira: ") + text(60) for i in range(16)]
    turn = "User: " + text(40) + "Mira:"
    for args in ([], ["--cache-reuse", "64"]):
        print(args or "defaults")
        server = start(binary, model, args)
        try:
            first = card + lore + "".join(history) + "Mira:"
            reply = complete("first prompt", first)
            complete("same prompt (another reply)", first)
            grown = first + reply + "\n" + turn
            complete("next turn", grown)
            complete("early lore entry replaced", grown.replace(lore, other_lore))
            late = grown.replace(lore, other_lore).removesuffix("Mira:") + lore + "Mira:"
            complete("lore entry added at the end", late)
            # Back to the first prompt, then what a full context does every turn.
            complete("(first prompt again)", first)
            complete("two oldest messages dropped", card + lore + "".join(history[2:]) + "Mira:")
        finally:
            server.terminate()
            server.wait()


def draft(binary, model, small):
    story = "Write a short scene in a tavern where a tired soldier meets an old friend.\n\nScene:"
    scene = ("Mira wiped the counter and looked up as the door opened. A tall man stepped in from the rain, water "
             "running from his cloak. He asked for bread and a room. She pointed at the stairs and told him the "
             "price. He paid in copper and said nothing more.")
    rewrite = (f"Text:\n{scene}\n\nRepeat the text above, but change the name Mira to Anna.\n\nRewritten text:\n")
    for args in ([], ["--spec-type", "draft-simple", "-md", small, "--spec-draft-n-max", "4"],
                 ["--spec-type", "ngram-simple"]):
        print(args or "defaults")
        server = start(binary, model, args)
        try:
            complete("warm up", "Hello", 8)
            for label, prompt in (("new prose", story), ("rewrite", rewrite)):
                for temperature in (0.0, 1.0):
                    complete(f"{label}, temperature {temperature}", prompt, 64, temperature)
        finally:
            server.terminate()
            server.wait()


if __name__ == "__main__":
    {"cache": cache, "draft": draft}[sys.argv[1]](*sys.argv[2:])
