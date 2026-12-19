# Wayfinder

A local voice agent for the Windows desktop. Call it by name ("Wayfinder…", or any name you give it) or with a hotkey, ask in English or Spanish, and it shows you on screen where things are — or does the task for you.

Everything runs on your own computer: the speech recognition, the model that reads your screen and the wake word. Nothing is sent to the cloud, and it costs nothing to run.

![Wayfinder pointing at the square root button in Windows Calculator, then at the navigation menu](docs/media/teach-me.gif)

*Asked "¿dónde saco la raíz cuadrada?" and then "how do I switch to the scientific calculator?": a ring and a label on what to use, and the answer under the window, about 2 seconds each, all on the local GPU.*

**Status: early work in progress.** The first stage, *Teach me* (it points at things on screen and never clicks), works from the command line; the hotkey and the voice come next.

## How it finds things

Wayfinder asks the foreground window what is on it before it looks at it:

1. **Accessibility tree first (about 2 s).** Windows UI Automation lists the window's buttons, tabs, menus and fields with their names and positions, read in one call (50–150 ms). The model gets that list as short text lines and answers with the number of an element, so Wayfinder knows its exact rectangle.
2. **Screenshot when that is not enough (about 6–9 s).** A canvas, a game or a remote desktop has no useful tree, and sometimes nothing in the list fits. Then the model looks at a screenshot of the window and answers with a point.

The model is forced to answer in a JSON schema, so a small model cannot ramble or return something that does not parse, and its step-by-step "thinking" is turned off, which saves seconds on a one-step question.

```text
> wayfinder ask "¿dónde saco la raíz cuadrada?" --window Calculator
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
| Speech | Whisper large-v3-turbo in [whisper.cpp](https://github.com/ggml-org/whisper.cpp) `whisper-server`, language detected per request | GPU, about 1.6 GB of VRAM |

The model servers are started on first use as hidden child processes inside a Windows job object, so they can never outlive Wayfinder, and they are stopped after 30 idle minutes (configurable) to give the memory back.

## Try it

You need Windows 10 or 11, a GPU with 8 GB of VRAM, and:

- `llama-server` from a llama.cpp release (the `win-vulkan-x64` build), and the Holo3.1-4B GGUF model with its `mmproj` file;
- `whisper-server` from whisper.cpp built with Vulkan, and a Whisper model (`ggml-large-v3-turbo.bin`).

Then:

```powershell
cargo build --release
.\target\release\wayfinder.exe servers  # the first run writes %APPDATA%\wayfinder\config.toml and stops
# put the paths to the servers and models in that file, then:
.\target\release\wayfinder.exe ask "where do I change the theme?"      # the foreground window, after 3 s
.\target\release\wayfinder.exe ask "¿dónde veo el historial?" --window Calculator
.\target\release\wayfinder.exe uia --window Calculator                 # what the accessibility tree gives
```

`blocked_windows` in the config lists windows Wayfinder must never read (password managers, banking, a work PC you are not allowed to automate): it refuses to look at them.

## Roadmap

1. **Teach me** — overlay that points with a ring and a label, hotkey, voice questions.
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
