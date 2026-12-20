# Desktop engine spike

Throwaway code that answers open question 1 in ARCHITECTURE.md: which engine should draw the desktop window, and can a native desktop UI sit beside the Svelte UI. Nothing here ships. Results are in `RESULTS.md`.

- `web/`: a small Svelte 5 chat UI (10 chat tabs, 3000 messages each, virtualized list, optional streaming). Build with `npm install && npm run build`, serve `web/dist` on `127.0.0.1:5199`.
- `host-wry/`: a window using the system webview (WebView2 on Windows) through `wry`.
- `host-servo/`: a window using Servo 0.9.0. `src/main.rs` is adapted from Servo's `winit_minimal.rs` example and stays under its license (MPL-2.0).
- `measure.ps1`: starts a program, waits, samples private memory of the program and every process it started (other programs are not counted) 5 times, reports the median, spread and free system RAM.
- `runall.ps1`: runs every case 3 times.

Safety: `measure.ps1` stops only processes that started after the script and after their parent. An earlier version matched on parent process id alone; because Windows reuses ids, it counted and closed the owner's own Firefox once. Do not run the Firefox cases while other Firefox windows are open, and ask the owner first.
- `stress.ps1` + `serve.py`: stress test (10 to 250 chats, 5 runs each). Start `python -I serve.py 5199`, then run `stress.ps1`. Results go to `results-stress-mem.tsv` and `results-stress.jsonl`. `noactivate.rs` makes the test windows appear without taking focus.
