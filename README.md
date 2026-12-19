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
- **Open settings**, **Open logs**, **Start with Windows** (a value under your user's `Run` key; no admin rights).

The icon's colour says what it is doing: pink waiting, red listening, amber thinking.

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
.\target\release\wayfinder-cli.exe uia --window Calculator                   # what the accessibility tree gives
.\target\release\wayfinder-cli.exe mics                                      # microphone names for the settings
.\target\release\wayfinder-cli.exe bench bench\windows-apps.toml --screenshot
```

`listen` takes a WAV file instead of the microphone when `WAYFINDER_FAKE_MIC` names one, which makes the voice pipeline testable without speaking. `wayfinder.exe --quit` closes the running app.

`blocked_windows` in the config lists windows Wayfinder must never read (password managers, banking, a work PC you are not allowed to automate): it refuses to look at them.

## Roadmap

1. **Teach me** — overlay that points with a ring and a label, hotkey, voice questions. *Done.*
2. **Do it** — clicks and typing, with safety rails: a physical mouse or key press pauses it, Esc twice stops it, risky steps need a confirmation that only a real click can give, and its own overlay is hidden from its screenshots.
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
