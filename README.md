# Wayfinder

A local voice agent for the Windows desktop. Call it by name ("Wayfinder…", or any name you give it) or with a hotkey, ask in English or Spanish, and it shows you on screen where things are — or does the task for you.

Everything runs on your own computer: the speech recognition, the model that reads your screen and the wake word. Nothing is sent to the cloud, and it costs nothing to run.

![Wayfinder pointing at the square root button in Windows Calculator, then at the navigation menu](docs/media/teach-me.gif)

*Asked "¿dónde saco la raíz cuadrada?" and then "how do I switch to the scientific calculator?": a ring and a label on what to use, and the answer under the window, about 2 seconds each, all on the local GPU.*

**Status: work in progress.** *Teach me* works: press the hotkey, ask out loud, and it points at what to use; it never clicks. *Do it*, the wake word and Hyper-V guests come next.

## Using it

`wayfinder.exe` lives in the taskbar's hidden icons. Bring the window you have a question about to the front, then:

1. Press **Ctrl+Alt+Space** (`hotkey` in the settings) and ask: "where do I change the theme?", "¿dónde veo el historial?".
2. It stops listening a moment after you stop talking (or press the hotkey again), writes down what you said and finds it.
3. A ring goes around what to use, with the answer under the window. **Esc** cancels at any time.

The microphone is opened when you press the hotkey and closed as soon as you stop talking, so the Windows microphone indicator shows exactly when Wayfinder hears you. The models load on the first request (about 20 s) and stay loaded; after that a spoken request takes about 3 s from the end of your sentence to the ring.

The icon's menu:

- **Model**: switch between the models listed in the settings (for example a computer-use model and a general one). The new one loads on the next request.
- **Free the memory now**: unloads both models at once, before a game for instance. They also unload by themselves after 30 idle minutes (`idle_unload_minutes`).
- **Open settings**, **Open logs**, **Open what it learned**, **Start with Windows** (a value under your user's `Run` key; no admin rights).

To have it **do** the task instead, press **Ctrl+Alt+Shift+Space** (`do_hotkey`), or start the request with "do it…" / "hazlo…" ("hazlo: cambia a modo científico"). Just "do it" after an answer does what it just showed you. See [Do it](#do-it).

The icon's colour says what it is doing: pink waiting, red listening, amber thinking, teal doing.

## How it finds things

Wayfinder asks the foreground window what is on it before it looks at it:

1. **Accessibility tree first (about 2 s).** Windows UI Automation lists the window's buttons, tabs, menus and fields with their names and positions, read in one call (50–150 ms). The model gets that list as short text lines and answers with the number of an element, so Wayfinder knows its exact rectangle.
2. **Screenshot when that is not enough (about 6 s).** A canvas, a game or a remote desktop has no useful tree, and sometimes nothing in the list fits. Then the model looks at a screenshot of the window and answers with a point. The window paints itself for that screenshot (`PrintWindow`), so whatever covers part of it, a password manager or a chat, is never in the picture.

The model is forced to answer in a JSON schema, so a small model cannot ramble or return something that does not parse, and its step-by-step "thinking" is turned off, which saves seconds on a one-step question.

```text
> wayfinder-cli ask "¿dónde saco la raíz cuadrada?" --window Calculator
accessibility answer in 2191 ms: Element(18)

Para calcular la raíz cuadrada, haz clic en el botón 'Raíz cuadrada'.
  label: Raíz cuadrada
  where: element 18, button "Square root" at Rect { left: 181, top: 509, right: 262, bottom: 579 }
```

## Do it

Wayfinder can carry a task out in the window, one step at a time: it reads the window's controls, the model picks the next step (click a control, type into a field, press a key, or say it is done), the ring shows what it is about to use for a moment, and it uses it.

Controls are used through UI Automation (Invoke, Select, Toggle, Expand, SetValue), so it needs no mouse and works on a window that is not in front. A real click is sent only for a control that offers none of those, and only if nothing covers it.

```text
> wayfinder-cli do "calculate 12 times 7" --window Calculator
  1. click button "One"
  2. click button "Two"
  3. click button "Multiply by"
  4. click button "Seven"
  5. click button "Equals"
  Done("Calculation complete. The result is 84.")
  total: 29.7 s
```

**The safety gate does not depend on the model:**

- **You can take over at any time.** A key, a click, the wheel or moving the mouse pauses the task (shortcuts with Ctrl, Alt or Win do not, so the hotkeys work). The hotkey goes on; **Esc** stops at any moment.
- **Risky steps are yours.** A control whose name means sending, deleting, paying, buying, closing, accepting, signing, installing or confirming ("Send", "Eliminar", "Don't save", "Yes" in a confirmation dialog…), in English or Spanish, and the Enter key, are never used by Wayfinder. It points at the control and waits up to a minute for **your own physical click** on it (or the key); anything else you do stops the task. Input sent by programs, Wayfinder's included, cannot confirm.
- It stays in the app it started in (following that app's dialogs), never types into a password field, never reads blocked windows, stops after `max_steps` (12) and stops when it repeats the same step.

The model reasons before each step (`do_thinking`). On a 4B model that is the difference between "12 × 7" done right and the model losing count (it typed 7 × 123456… without it); it costs about 5 s a step instead of 3. Measured on Windows Calculator with Holo3.1-4B:

| Task | Steps | Time | Result |
| --- | --- | --- | --- |
| calculate 12 times 7 | 5 | 30 s | 84 |
| calcula 45 menos 8 | 5 | 33 s | 37 |
| switch to scientific mode | 2 | 18 s | done |
| vuelve al modo estándar | 4 | 52 s | done, with two needless clicks on the way |

When a task finishes, the steps that worked are kept as a lesson, without the wrong turns (a menu opened and closed again), and a similar task later gets them as a hint. `wayfinder-cli do` runs a task from a terminal; there, risky steps simply stop, because only the tray app can wait for your own click.

## How it learns

Wayfinder gets better at the apps you use without retraining anything: it keeps short lessons on your computer, in `%LOCALAPPDATA%\wayfinder\lessons.json`, plain JSON you can read, edit or delete.

- **You click what it pointed at.** After an answer it watches for your next click, for 30 s. A physical click on the ring confirms the answer. Clicks sent by programs never count.
- **You correct it.** Say "no, …" right after an answer ("No, that's wrong, I meant the memory", "no, es el de arriba"). It asks again with what you said, without the element you rejected, and when you click the new answer that becomes the lesson. A correction replaces the wrong lesson.
- **You find it yourself.** If you click another control of the same window instead, it notes that. It only uses it once the same thing has happened twice, since a single click elsewhere may be unrelated.

The same request in the same app, with that control on screen, is then answered from memory in about 0.2 s, without waiting for the model (even while it is still loading). A similar request gives the model the lesson as a hint. Without lessons, the prompt is exactly the one measured below.

```text
> wayfinder-cli listen --times 2 --window Calculator
request: Where can I see the history?
  where: element 35, tab "There's no history yet. History"
request: Where can I see the history?  (correction)       <- "No, that's wrong. I meant the memory."
  where: element 37, tab "There's nothing saved in memory. Memory"

> wayfinder-cli listen --window Calculator                  (with a lesson for it)
request: Where can I see the history?  (from memory)
  total: 218 ms
```

`wayfinder-cli lessons` lists what it learned and `wayfinder-cli forget` deletes it; `learn = false` in the settings turns learning off.

## Session log

Every request is written to `%LOCALAPPDATA%\wayfinder\journal\YYYY-MM.jsonl`: the time, the app's process name, what you asked, what it pointed at and how long it took. Never the screen, what you type or the window's title.

With `[journal] dir` set, for instance to a folder of an Obsidian vault, Wayfinder also adds a digest of each session to a monthly Markdown note once it has been idle for `idle_minutes` (and when it quits): one line per request and what it learned. A new note starts with `header`, which can be a YAML frontmatter.

```markdown
## 2026-12-19 · 14:05–14:21

4 requests · 4 answered · 1 from memory · average 1.6 s

- 14:05 · CalculatorApp · «where can I see the history?» → tab "History" ✓
- 14:09 · work (details omitted)
- 14:21 · mspaint · «how do I erase part of the drawing?» → button "Eraser" (from memory)
```

The digest keeps only the names of controls (buttons, tabs, menus); a list item, a link or a document could be an email subject or a file name, so they appear only as their kind. Windows that match `[journal] private` are logged as "work (details omitted)", and blocked windows are not logged at all.

## What it draws

- A **ring** around what to use, pulsing for a moment so the eye finds it, with a short label.
- A **status pill** under the window: what you asked while it thinks, then the answer.

Both are click-through, always-on-top layered windows that never take the focus. They are also excluded from screen capture: Wayfinder's own screenshots never contain its ring, and neither do your screen recordings or screen shares. (`--visible-to-capture` turns that off, which is how the demo above was recorded.)

## What runs

| Part | What | Where it runs |
| --- | --- | --- |
| Wayfinder | Rust; UI Automation, screen capture, the model servers' lifecycle | CPU, a few MB |
| Screen model | [Holo3.1-4B](https://huggingface.co/Hcompany) (Apache 2.0), a 4B vision model trained to use computers, in [llama.cpp](https://github.com/ggml-org/llama.cpp) `llama-server` | GPU (Vulkan, so AMD and NVIDIA alike), about 4 GB of VRAM |
| Speech | Whisper large-v3-turbo in [whisper.cpp](https://github.com/ggml-org/whisper.cpp) `whisper-server`, language detected per request; its encoder looks at 15 s of audio instead of 30, which halves the time per request (0.6 s for a short question) | GPU, about 1.6 GB of VRAM |

The model servers are started on first use as hidden child processes inside a Windows job object, so they can never outlive Wayfinder, and they are stopped after 30 idle minutes (configurable) to give the memory back.

## How well it points

`wayfinder-cli bench bench/windows-apps.toml` asks 15 questions about Windows Calculator and Paint, in English and Spanish, and counts the answers that land on the right element. Measured on an RX 6600 (8 GB), Q6_K models:

| Model | Accessibility list first | Screenshot only |
| --- | --- | --- |
| Holo3.1-4B | 12/15, 2.2 s | 6/15, 5.8 s |
| Qwen3.5-4B, Huihui's abliterated build (a general model with the same base as Holo) | 13/15, 2.3 s | 5/15, 5.9 s |

Two things show. The accessibility list is far more reliable than pixels at this size. And on the list a general 4B model does as well as one trained for computer use, so it is worth trying the models you have with `bench` and your own questions.

## Try it

You need Windows 10 or 11, a GPU with 8 GB of VRAM, and:

- `llama-server` from a llama.cpp release (the `win-vulkan-x64` build), and the Holo3.1-4B GGUF model with its `mmproj` file;
- `whisper-server` from whisper.cpp built with Vulkan, and a Whisper model (`ggml-large-v3-turbo.bin`).

Then:

```powershell
cargo build --release
.\target\release\wayfinder.exe   # the first run writes %APPDATA%\wayfinder\config.toml from the example
# put the paths to the servers and models in that file (the icon's menu opens it), then press Ctrl+Alt+Space
```

`wayfinder-cli.exe` runs the same pipeline from a terminal, for trying things and measuring:

```powershell
.\target\release\wayfinder-cli.exe ask "where do I change the theme?"       # the foreground window, after 3 s
.\target\release\wayfinder-cli.exe ask "¿dónde veo el historial?" --window Calculator
.\target\release\wayfinder-cli.exe listen --window Calculator                # spoken
.\target\release\wayfinder-cli.exe do "switch to scientific mode" --window Calculator
.\target\release\wayfinder-cli.exe uia --window Calculator                   # what the accessibility tree gives
.\target\release\wayfinder-cli.exe mics                                      # microphone names for the settings
.\target\release\wayfinder-cli.exe lessons                                   # what it learned
.\target\release\wayfinder-cli.exe bench bench\windows-apps.toml --screenshot
```

`listen` takes a WAV file instead of the microphone when `WAYFINDER_FAKE_MIC` names one (several separated by `;`, one per request, with `--times N`), which makes the voice pipeline testable without speaking. `WAYFINDER_DATA_DIR` moves the logs, lessons and journal elsewhere for a test. `wayfinder.exe --quit` closes the running app, and `wayfinder.exe --config <path>` starts it with another settings file.

`blocked_windows` in the config lists windows Wayfinder must never read (password managers, banking, a work PC you are not allowed to automate): it refuses to look at them.

## Roadmap

1. **Teach me** — overlay that points with a ring and a label, hotkey, voice questions. *Done.*
   - **Lessons and session log** — learns from your clicks and corrections; a digest of each session for your notes. *Done.*
2. **Do it** — clicks and typing through UI Automation, behind a safety gate: your input pauses it, Esc stops it, risky steps are left to your own click. *Done.* Next: tasks in windows without accessible controls (from a screenshot).
3. **Wake word** — a tiny on-device model that only knows "Wayfinder", so nothing else you say is ever processed.
4. **Hyper-V guests** — a small agent inside a Hyper-V VM, reached over a Hyper-V socket, so Wayfinder can work inside the VM too.
5. **Spoken replies** and a heavier model for harder tasks.

## Development

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

MIT
