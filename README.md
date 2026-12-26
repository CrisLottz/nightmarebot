<p align="center">
  <img src="docs/brand/wayfinder_logo_512.png" alt="The Wayfinder logo: a striped pointer with an eye, inside a viewfinder" width="140">
</p>

<h1 align="center">Wayfinder</h1>

<p align="center">
  <b>A local voice agent for the Windows desktop.</b><br>
  Call it by name, ask in English or Spanish, and it does the task in the window,<br>
  tells you what the window says, or shows you on screen where things are.
</p>

<p align="center">
  <a href="https://github.com/CrisLottz/wayfinder/tags"><img alt="Version" src="https://img.shields.io/github/v/tag/CrisLottz/wayfinder?label=version&style=flat-square&color=8C1D33"></a>
  <a href="https://github.com/CrisLottz/wayfinder/actions/workflows/ci.yml"><img alt="Checks" src="https://img.shields.io/github/actions/workflow/status/CrisLottz/wayfinder/ci.yml?branch=main&label=checks&style=flat-square"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/github/license/CrisLottz/wayfinder?style=flat-square&color=8C1D33"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-8C1D33?style=flat-square">
  <img alt="Runs on your PC, free" src="https://img.shields.io/badge/runs-on%20your%20PC%2C%20free-8C1D33?style=flat-square">
</p>

<p align="center">
  <a href="https://www.rust-lang.org"><img alt="Rust" src="https://img.shields.io/badge/Rust-2A2E35?style=for-the-badge&logo=rust&logoColor=ECE7DC"></a>
  <a href="https://github.com/ggml-org/llama.cpp"><img alt="llama.cpp" src="https://img.shields.io/badge/llama.cpp-2A2E35?style=for-the-badge"></a>
  <a href="https://github.com/ggml-org/whisper.cpp"><img alt="whisper.cpp" src="https://img.shields.io/badge/whisper.cpp-2A2E35?style=for-the-badge"></a>
  <a href="https://www.vulkan.org"><img alt="Vulkan" src="https://img.shields.io/badge/Vulkan-2A2E35?style=for-the-badge"></a>
  <a href="https://github.com/sonos/tract"><img alt="ONNX in tract" src="https://img.shields.io/badge/ONNX%20%C2%B7%20tract-2A2E35?style=for-the-badge&logo=onnx&logoColor=ECE7DC"></a>
  <br>
  <img alt="UI Automation" src="https://img.shields.io/badge/UI%20Automation-2A2E35?style=for-the-badge">
  <img alt="WebView2" src="https://img.shields.io/badge/WebView2-2A2E35?style=for-the-badge">
  <img alt="Hyper-V sockets" src="https://img.shields.io/badge/Hyper--V%20sockets-2A2E35?style=for-the-badge">
  <a href="https://huggingface.co/hexgrad/Kokoro-82M"><img alt="Kokoro TTS" src="https://img.shields.io/badge/Kokoro%20TTS-2A2E35?style=for-the-badge&logo=huggingface&logoColor=ECE7DC"></a>
  <a href="#claude-optional-and-paid"><img alt="Claude API, optional" src="https://img.shields.io/badge/Claude%20API-optional-2A2E35?style=for-the-badge&logo=claude&logoColor=ECE7DC&labelColor=2A2E35&color=8C1D33"></a>
  <img alt="Python, for training and Kokoro" src="https://img.shields.io/badge/Python-2A2E35?style=for-the-badge&logo=python&logoColor=ECE7DC">
</p>

<p align="center">
  <a href="#getting-started">Getting started</a> ·
  <a href="#use-any-model">Use any model</a> ·
  <a href="#at-a-glance">Features</a> ·
  <a href="#roadmap">Roadmap</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <img src="docs/media/teach-me.gif" alt="Wayfinder pointing at the square root button in Windows Calculator, then at the navigation menu">
</p>

<p align="center"><em>Asked "¿dónde saco la raíz cuadrada?" and then "how do I switch to the scientific calculator?":<br>a ring and a label on what to use, and the answer under the window, about 2 seconds each, all on the local GPU.</em></p>

Call it by name ("Wayfinder…", or any name you give it) or with a hotkey. By default everything runs on your own computer: the speech recognition, the model that reads your screen and the wake word. Nothing is sent to the cloud, and it costs nothing to run. It works with [the model you choose](#use-any-model): any vision model llama.cpp can run, or a Claude model as an optional, paid choice.

> [!NOTE]
> **Work in progress, version 0.7.1** ([changelog](CHANGELOG.md)). *Do it*, *Teach me*, the wake word, Hyper-V VMs and spoken answers work: call it by name or press the hotkey, ask out loud, and it does it for you, answers about what the window shows, or points at what to use when you ask to be taught, on this PC or inside a VM.

## Contents

- [At a glance](#at-a-glance): what it does, what it does not do yet, and how you talk to it
- [Getting started](#getting-started) and [Use any model](#use-any-model)
- **Using it:** [Using it](#using-it) · [Answers in words](#answers-in-words) · [Follow-ups](#follow-ups) · [Preferences](#preferences) · [Music](#music) · [Tabs and windows](#tabs-and-windows) · [Settings](#settings) · [Do it](#do-it) · [Windows without controls](#windows-without-controls) · [The wake word](#the-wake-word) · [Windows inside a VM](#windows-inside-a-vm) · [Spoken answers](#spoken-answers) · [What it draws](#what-it-draws)
- **How it works:** [How it finds things](#how-it-finds-things) · [Claude, optional and paid](#claude-optional-and-paid) · [How it learns](#how-it-learns) · [Session log](#session-log) · [What runs](#what-runs) · [How well it points](#how-well-it-points) · [How fast a step is](#how-fast-a-step-is)
- [Command line](#command-line) · [Roadmap](#roadmap) · [Versions](#versions) · [Development](#development) · [License](#license)

## At a glance

### What it does

- **Does tasks in a window**, one step at a time: clicks, typing, shortcuts, scrolling, dragging, opening an app from the Start menu and switching to a window you have open; in a game or a canvas, from a screenshot. "Abre el bloc de notas y escribe hola", "where is the history?" and "switch to scientific mode" are all done for you. See [Do it](#do-it).
- **Answers about what a window shows**: what an error means, a sum, a summary, a translation. It can also answer about another window you name, or about everything you have open. See [Answers in words](#answers-in-words).
- **Teaches when you ask** ("explain to me how…", "enséñame…"): a lesson, step by step and across windows. It opens the app the lesson needs, then points at each control, says what to do, and waits for your click before reading the window again and pointing at the next; "show me around" gives a numbered tour of the window. See [What it draws](#what-it-draws).
- **Plays your music like a phone assistant**: "skip that song", "eskipea esa canción", "pausa la música", "set volume to 30%", "what's playing?" are done at once, in about 20 ms and without the model, in Spotify, YouTube Music or whatever app is playing. See [Music](#music).
- **Keeps the thread**: follow-ups for five minutes, corrections ("no, I meant…"), preferences you tell it to remember, and lessons from your clicks. See [Follow-ups](#follow-ups), [Preferences](#preferences) and [How it learns](#how-it-learns).
- **Works inside Hyper-V VMs** through a small agent in the VM. See [Windows inside a VM](#windows-inside-a-vm).
- **Stays in your hands**: your mouse or keyboard pauses a task, Esc stops anything, risky steps (send, delete, pay…) wait for your own click, and windows you block are never read.

### What it does not do (yet)

- **Hear you while it works or talks, when you call it.** Say its name, or tap Shift, at any moment: during a task what you say is added to it and it keeps its thread; while it answers, the answer is cut short and it listens. Talking over it without the name does nothing.
- **Risky steps by itself.** Deleting, paying, closing without saving, confirming: it points and waits for your click, every time. Sending is read back to you and waits for your "sí". From the terminal those tasks stop there.
- **Precise clicks in windows without accessible controls**: in canvases, games, remote desktops and some old apps it acts from a screenshot, and a 4B model's spot can miss a small target (see [Windows without controls](#windows-without-controls)).
- **Anything outside the windows**: no files, commands, web searches or messages of its own; it acts only through what a window offers, like you would. It never presses the Windows key and never types into a password field.
- **Long tasks**: at most 12 calls to the model (`max_steps`); the steps it plans together in one call (typing 12 × 8 in Calculator) count once. When a click or a key changes the window a lot (a chat, a page or a dialog opens), or brings up a new field before a step that types, the steps planned with it are dropped and the model looks again. With the local 4B model a task of more than a few steps often goes wrong; Claude is much steadier.
- **Inside a VM**: no switching to another of the VM's windows; a task goes on in the window it started in, the apps it opens, and their dialogs.
- **Dragging between windows**: only within one window.
- **Remembering past conversations**: only the last four exchanges, for five minutes. Preferences and lessons are what lasts.
- **Other systems**: Windows 10 or 11 only, and the local screen model needs a GPU with about 5 GB of VRAM or more; with less, a [cloud model](#use-any-model) answers instead.

### How you talk to it

| You | Wayfinder |
| --- | --- |
| Say "Wayfinder, …", or press **Ctrl+Alt+Space**, and ask | Listens until you stop talking, then does it, answers or points (below) |
| Ask for something: "abre el bloc de notas", "where is the history?", "¿cómo cambio el fondo?" | Shows what it heard for 2 s, then does it step by step |
| Ask about the window: "what does this error mean?", "is there a dark mode?", "resume este correo" | Answers in words, under the window and out loud |
| Ask to be taught: "explain to me how…", "show me where…", "walk me through…", "enséñame…", "dime dónde…" | A lesson: it opens what is needed, points at each control in turn, says what to do and waits for your click |
| "Show me around", "explícame esta ventana" | A tour: up to five numbered rings |
| "What do I have open?", or a question naming another window | Answers from those windows |
| "And the other one?", "ciérralo", within five minutes | Goes on from the last exchanges |
| "No, I meant…" right after an answer | Asks again without what it got wrong, and learns from your click |
| "Remember that…", "forget what I told you" | Keeps or drops a preference |
| "Do it" / "hazlo" after an answer, or **Ctrl+Alt+Shift+Space** | Does what it just showed you, or does the task whatever it sounds like |
| **The name**, or **tap Shift**, during a task | Listens: "stop" / "para" ends it, anything else is added to the task, which keeps the rest ("mejor en la carpeta Descargas" changes only that) |
| **The name** while it thinks or says an answer, or **the hotkey** while it thinks | Cuts it short and listens to a new request, which knows the one it cut: "Wayfinder, no, the other window" refers to it |
| Move the mouse or press a key during a task | Pauses. Call it by name or press the hotkey: "sigue" / "go on" goes on, anything else is a new request in place of the paused task. A pause ends the task after a minute |
| **Esc** | Stops whatever it is doing, at once. Only that one press is taken from the app in front |
| It reaches a risky step | Points at it and waits up to a minute for your own click; a send is read back and confirmed by voice |
| You click the ring after an answer | Learns that it was right |

## Getting started

### What you need

| Part | What you need |
| --- | --- |
| **System** | Windows 10 or 11 |
| **GPU** | About 8 GB of VRAM for a local 4B model and Whisper together; from about 5 GB the [setup](#first-run) picks a smaller quantization or runs Whisper on the processor. Vulkan, so AMD and NVIDIA alike. With a cloud model picked, the local model stays unloaded and the GPU holds only Whisper, about 1.6 GB |
| **Screen model** | `llama-server` from a [llama.cpp](https://github.com/ggml-org/llama.cpp) release (the `win-vulkan-x64` build) and a vision model in GGUF with its `mmproj` file: Holo3.1-4B by default, or [another one](#use-any-model). The setup downloads them. A Claude model needs an Anthropic API key instead |
| **Speech** | `whisper-server` from [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and a Whisper model (large-v3-turbo). The setup downloads them; a build of your own with Vulkan runs it on any GPU |
| **Optional** | Python with `kokoro-onnx` for the Kokoro voice ([Spoken answers](#spoken-answers)); Hyper-V for [VMs](#windows-inside-a-vm) |

### Install

Get Wayfinder itself, either way:

- **Download it.** From 0.8.0 on, each version is on the [Releases](https://github.com/CrisLottz/wayfinder/releases) page as a zip with the three programs and `Install.cmd`. Unblock the zip (right-click → Properties → **Unblock**), unzip it, and run `Install.cmd`, which does the `--install` below. The programs are not signed, so Windows may say "Windows protected your PC": choose **More info**, then **Run anyway**. The release page gives the zip's SHA-256.

  **New versions.** Turn on **Say when there is a new version** in the settings (`check_updates`; off by default, since it is a request to the internet) and Wayfinder asks GitHub once a day for its latest release, sending nothing about you or your PC. A newer one is told once and offered in the icon's menu. Only if you pick it there is it downloaded, checked against the size and SHA-256 GitHub gives, and installed in place of the one you have; your settings stay.
- **Build it**, with Rust and the Visual Studio Build Tools (the Windows SDK's `rc.exe` puts the icon into the programs):

  ```powershell
  cargo build --release
  .\target\release\wayfinder.exe --install
  ```

`--install` copies the programs to `%LOCALAPPDATA%\wayfinder\app\`, puts Wayfinder on the desktop and in the Start menu with its logo, and starts it, so from then on it opens with a click.

### First run

1. The first run writes `%APPDATA%\wayfinder\config.toml` from the example and opens the settings window on **Setup**, which shows your graphics card, what Wayfinder needs for it and how much that is to download. One click downloads it, checks each file and writes its path into the settings. What you already have is not downloaded again, and paths you set by hand stay. The same from a terminal: `wayfinder-cli setup`, then `wayfinder-cli setup --yes`.
2. List in `blocked_windows` the windows Wayfinder must never read (password managers, banking, a work PC you are not allowed to automate): it refuses to look at them.
3. Bring a window to the front, press **Ctrl+Alt+Space** and ask. The models load on the first request, in about 20 s.

### What the setup downloads

Each file is one exact version from its makers, pinned in `src/setup.rs` with its size and SHA-256. A file that does not match is deleted, not used, and a download cut short goes on where it stopped. Programs go to `%LOCALAPPDATA%\wayfinder\tools\` and models to `%LOCALAPPDATA%\wayfinder\models\`.

| Part | What | From |
| --- | --- | --- |
| Screen server | llama.cpp b13368, the Vulkan build (29 MB) | [ggml-org/llama.cpp](https://github.com/ggml-org/llama.cpp/releases/tag/b13368) |
| Screen model | Holo3.1-4B at Q6_K (3.7 GB) or Q4_K_M (2.9 GB), and its vision projector (350 MB) | [mradermacher/Holo-3.1-4B-GGUF](https://huggingface.co/mradermacher/Holo-3.1-4B-GGUF), Apache 2.0 |
| Speech server | whisper.cpp b5907: the CUDA 12.4 build on NVIDIA (700 MB), the processor one elsewhere (9 MB) | [ggml-org/whisper.cpp](https://github.com/ggml-org/whisper.cpp/releases/tag/b5907) |
| Speech model | Whisper large-v3-turbo (1.5 GB), or its Q5_0 quantization (550 MB) | [ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp), MIT |

How it chooses, from the card DXGI reports and its own memory:

- **The screen model** is the largest quantization that fits with about 1.2 GB to spare for its context. With too little memory (or no card), nothing for it is ticked: a [cloud model](#use-any-model) is the better choice, and the local one can still be ticked.
- **Whisper** runs on an NVIDIA card with CUDA, at full size when Q6_K still fits beside it and quantized when that makes room. On AMD and Intel it runs on the processor, quantized, because whisper.cpp publishes no Vulkan build for Windows; it is slower there than on a GPU.

### Updating and removing

- **Updating:** run `--install` again from a newer build. It closes the running Wayfinder, copies over it and starts it again. If "Start with Windows" was on, it now starts the installed copy.
- **Taskbar:** to keep it there, right-click the shortcut and choose **Pin to taskbar** (on Windows 11, under **Show more options**). Windows lets no program pin itself.
- **Clicking it while Wayfinder runs** opens the settings window.
- **Removing it:** `wayfinder.exe --uninstall` takes the shortcuts and the start with Windows away. The programs stay in that folder, and your settings, lessons and journal stay in `%APPDATA%\wayfinder` and `%LOCALAPPDATA%\wayfinder`.

## Use any model

Wayfinder is not tied to one model. List as many as you like under `[[models]]` in the settings and switch between them from the icon's **Model** menu; the new one loads on the next request.

| Kind | What works | Cost and privacy |
| --- | --- | --- |
| **Local** | Any vision-language model that llama.cpp can run: a GGUF file and its `mmproj`. Holo3.1-4B, trained to use computers, is the default; a general model, Qwen3.5-4B, pointed as well from the accessibility list ([How well it points](#how-well-it-points)) | Free, on your GPU; nothing leaves your PC |
| **Claude** | Any Claude model through the Anthropic API: Claude Haiku 5.5 for speed, Claude Sonnet 5.6 or Claude Opus 5.6 for long tasks and crowded windows | Paid per question, with a monthly limit; [private windows](#claude-optional-and-paid) never go to it |
| **Any OpenAI-compatible endpoint** | In the cloud: OpenAI, Gemini's OpenAI endpoint, OpenRouter, Groq and the like. On your PC: Ollama, LM Studio, vLLM, a `llama-server` you start yourself ([Other providers](#other-providers)) | Cloud: paid per question, counted toward the same monthly limit when you give its price; private windows never go to it. On your PC (`localhost`): free and private |

```toml
[[models]]                        # local: any vision model llama.cpp runs
name = "Holo3.1-4B"
model = 'D:\Models\holo-3.1-4b\Holo-3.1-4B.Q6_K.gguf'
mmproj = 'D:\Models\holo-3.1-4b\Holo-3.1-4B.mmproj-q8_0.gguf'

[[models]]                        # Claude, through the Anthropic API
name = "Claude Haiku 5.5 (cloud)"
claude = "claude-haiku-5-5"

[[models]]                        # any OpenAI-compatible endpoint: Ollama here
name = "Qwen3-VL 8B (Ollama)"
base_url = "http://localhost:11434/v1"
api_model = "qwen3-vl:8b"
```

- **Why a vision model.** Wayfinder reads a window's controls as text first, but answers in words and the screenshot path send a picture, so a local model is always started with its `mmproj`.
- **Every answer parses.** Answers are forced into a JSON schema (llama.cpp's grammar, Claude's structured outputs, `response_format: json_schema` on an endpoint), so even a small general model cannot return something Wayfinder cannot use. An endpoint that does not take a schema is told it in words, and the JSON is read out of what it writes. How *well* it does the job still depends on the model: `wayfinder-cli bench` measures yours on your own windows.
- **Bigger models.** One that does not fit in the GPU next to Whisper can keep part of its layers in RAM with `extra_args = ["-ngl", "24"]` in its entry: slower, but it runs. See [How fast a step is](#how-fast-a-step-is).
- **A Claude model Wayfinder does not know** works too: give its price per million tokens with `input_price` and `output_price`, so the monthly limit can count it.

## Using it

`wayfinder.exe` lives in the taskbar's hidden icons. Bring the window you have a question about to the front, then:

1. Press **Ctrl+Alt+Space** (`hotkey` in the settings) and ask: "where do I change the theme?", "¿dónde veo el historial?". Or, with the [wake word](#the-wake-word) on, just say it: "Wayfinder, where do I change the theme?".
2. It stops listening a moment after you stop talking, over music too: a small model on your PC tells a voice from other sounds. Only somebody else talking about as loud as you, such as a TV beside you, can keep it listening (press the hotkey again to end), writes down what you said and finds it.
3. It does it for you: what it heard is shown for 2 s, then a ring shows what each step is about to use. If you asked to be taught ("explain to me how…", "enséñame…"), it gives a lesson instead: it opens or switches to the window the lesson needs, and each click or key is yours. A ring goes around the control, the caption and the voice say what to do, and once you click it reads the window again and points at the next one. Clicking somewhere else just makes it look again; the title bar's controls are never pointed at. **Esc** cancels at any time.

A question about what the window shows gets an answer in words instead: "what does this error mean?", "summarize this email", "how many files are selected?", "¿cuánto suma esta columna?", "léeme el asunto". See [Answers in words](#answers-in-words).

The microphone is opened when you press the hotkey and closed as soon as you stop talking, so the Windows microphone indicator shows exactly when Wayfinder hears you (with the wake word on, it stays open, and the hotkey uses it as it is: see below). The models load on the first request (about 20 s) and stay loaded; after that a spoken request takes about 3 s from the end of your sentence to the ring.

The icon's menu:

- **Model**: switch between the models listed in the settings (for example a computer-use model, a general one, or [Claude](#claude-optional-and-paid): see [Use any model](#use-any-model)). The new one loads on the next request.
- **Language**: Spanish or English, for everything at once: the menu and captions, what Whisper listens for, the replies and their voice. Nothing is detected: with Spanish picked, a request is written down as Spanish and answered in Spanish. (Whisper guessing the language got it wrong often enough to matter: a request that starts with an English name, such as the wake word, tipped it towards English, and then it translates the request instead of writing it down.) Before a pick, it is the language of Windows or `ui_language`.
- **Voice** (with spoken answers on): female and male voices for the language picked, the local Kokoro voices first, then Microsoft's online neural voices, marked as such because the reply's text goes to Microsoft to be said (see [Spoken answers](#spoken-answers)).
- **Free the memory now**: unloads both models at once, before a game for instance. They also unload by themselves after 30 idle minutes (`idle_unload_minutes`).
- **Open settings** (the settings window: see [Settings](#settings)), **Open logs**, **Open what it learned**, **Open my preferences**, **Forget my preferences** (see [Preferences](#preferences)), **Clear the drawings** (see [What it draws](#what-it-draws)), **Speed of the steps** (see [Do it](#do-it)), **Caption** (its style and size: see [What it draws](#what-it-draws)), **Think before each step** (see [Choosing a tier](#choosing-a-tier)), **Finish without checking the result** (see [Do it](#do-it)), **Start with Windows** (a value under your user's `Run` key; no admin rights).
- **Listen for "Wayfinder"**: the wake word, on and off (when the settings enable it).
- **Say the answers out loud**: [spoken answers](#spoken-answers), on and off (when the settings enable them).
- **Do what I ask (instead of showing me how)**: on by default. A request is carried out for you, whether it is a command ("open File Explorer and create a folder called Test", "abre el bloc de notas") or a question about how ("where is the history?", "¿cómo cambio el fondo?"), after a two-second preview you can stop with Esc. It points and explains instead only when you ask to be taught: "explain to me how…", "break down how…", "show me how / where…", "walk me through…", "explícame cómo…", "dime dónde…", "enséñame…". Questions about what the window shows ("what does this error mean?", "is there a dark mode?", "resume este correo") are answered in words. Off, a question is pointed at and only the ways below make it act.

To have it **do** the task in any case, press **Ctrl+Alt+Shift+Space** (`do_hotkey`), or start the request with "do it…" / "hazlo…" ("hazlo: cambia a modo científico"). Just "do it" after an answer does what it just showed you. See [Do it](#do-it).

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

## Answers in words

A request that starts like a question about the window ("what…", "why…", "explain…", "summarize…", "read me…", "how much / how many…", "¿qué significa…?", "resume…", "léeme…", "¿cuánto…?", "dime…") is answered in words, under the window and out loud, instead of pointing. Questions about where or how to do something ("where…", "how do I…", "what do I click…", "¿dónde…?", "¿cómo…?", "¿qué hago para…?") are done for you, or pointed at when you ask to be taught ("explain to me how…", "enséñame…") or **Do what I ask** is off.

- **What the model sees**: a picture of the window and the text of up to 200 of its controls (8,000 characters at most), so it can quote a figure or an error code exactly. When the window comes out black in a capture, the text alone.
- **What it says**: only what the window shows or what follows plainly from it (a sum, a meaning, a summary), in at most three short sentences unless you ask for something to be read word for word. A reading that does not fit in one answer ends in "…" where it was cut. When the window does not show the answer, it says so.
- **What is kept**: the answer may repeat what is on screen, an email or a document, so the log keeps only its length and how long it took, also when something goes wrong with it, and the session log only the request.
- **How long**: about 1.5–2 s with [Claude](#claude-optional-and-paid), 5–7 s with the local 4B model once it is loaded. A private window is always answered by the local model.

```text
> wayfinder-cli ask "¿Cuánto suman los artículos de la lista?" --window "Order demo"
La suma de los artículos de la lista es de 20.50.
  where: words
```

### Another window, or the whole screen

- **A window by its name**: a question that names another open window by its app or the end of its title ("what does the error in Notepad say?", "¿qué dice el correo en Outlook?", "resume el PDF en Chrome") is answered from that window, as if it were in front, without bringing it forward. Blocked windows and VM windows are never picked.
- **The whole screen**: "what do I have open?", "summarize my screen", "¿qué tengo abierto?", "resume mi pantalla" reads the window in front and up to three more, each on its own as above, lists up to eight others by app and title, and answers about all of them, saying which window something is in. "Can you see both of my screens?", "¿qué ves?" go here too. With them goes a picture of each monitor, in which every blocked window, and every private window when a Claude model answers, is painted black where it shows, its dialogs too (a private window covered by another one hides nothing of it; the windows are laid back to front). For a Claude model a VM's window is black as well, except the window in front inside it when the agent there says it is not private. Blocked windows are left out of the text altogether, and so are private windows when a Claude model answers (a private window in front makes the local model answer, as always). With the local 4B model it took about 10 s for four windows.

**The selected text.** "Translate what I selected", "resume lo que seleccioné" and "explain this" with something selected are answered from that text alone, which is quicker and cheaper than reading the window. It works where the app tells Windows what is selected, and not inside a VM.

**Windows to keep away.** "This window is private" / "esta ventana es privada" adds the app in front (in a browser, the site its title ends with) to `[journal] private`: from then on only a model and a voice on this PC deal with it. "Never read this window" / "nunca leas esta ventana" adds it to `blocked_windows`. Wayfinder says what it added; it is taken out in the settings.

## Follow-ups

Wayfinder keeps the last four exchanges for five minutes after the last one, so a request can go on from the one before:

- "How much is the first item?" → "And the last one?" → "Translate that into Spanish."
- "Abre el bloc de notas" → "Y ahora ciérralo".
- "¿Dónde está el historial?" → "¿Y ese qué hace?"

A request is taken for a follow-up when it starts with "and…" / "y…" / "also…" / "también…", points back ("it", "that", "the other one", "eso", "la segunda"), or starts with a Spanish verb with a pronoun joined to it ("ciérralo", "tradúcelo"). Only then are the exchanges before it added to the question, so a request that stands alone is asked exactly as before. A follow-up of an answer in words, within two minutes, is answered in words too.

The conversation lives in memory only and is never written anywhere, since a reply may repeat what was on screen. A Claude model is never told about an exchange in a private window. In a test with three questions in a row, Claude Haiku 5.5 got all three; the local 4B model got two, and translated the window's error message instead of its own last answer.

## Preferences

Tell Wayfinder what to keep in mind on every request, and it does until you say otherwise:

- "Remember that I prefer Outlook for email", "recuerda que prefiero Spotify a YouTube Music", "de ahora en adelante, abre los PDF con Edge", "from now on, answer briefly".
- "Forget what I told you" / "olvida lo que te dije", or **Forget my preferences** in the menu, empties them (the old file stays as `preferences.md.bak`).

They live in `%APPDATA%\wayfinder\preferences.md`, one per line, so you can also write or edit them by hand (**Open my preferences** opens them in the settings window). Each one is added to the question for pointing, answers in words and "do it" (the newest 20, each up to 200 characters). When a Claude model answers, they go to Claude too: never put a password there. What you asked to keep in mind is not written to the log or the session log.

## Music

Media requests skip the model: Wayfinder knows them by their words and uses Windows' own media controls, the ones in the volume flyout. They work with any app listed there: a music app on the desktop, or a browser tab playing YouTube Music, YouTube or a web player.

| Say | It does |
|---|---|
| "Skip that song", "next song", "salta esa canción", "eskipea", "pon otra" | Next song |
| "Go back one track", "pon la anterior" | The song before |
| "Pause the music", "pausa", "para la música" / "play", "dale play", "pon música" | Pause / play |
| "Shuffle", "pon aleatorio" · "repeat this song", "repite la lista", "repeat off" | Shuffle and repeat |
| "Go back 10 seconds", "adelanta 30 segundos", "play it again" | Seek, or back to the start |
| "Set volume to 30%", "sube el volumen", "baja la música", "mute" | Windows' volume |
| "Baja el volumen de Spotify", "silencia YouTube" | That app's own volume in the mixer |
| "What's playing?", "¿qué canción es esta?" | The title and the artist, said out loud |
| "Play Patience by Tame Impala", "pon Kanye West en Spotify", "play Radiohead on shuffle" | Opens the player's search for it; the model only plays the top result |

- **Which app:** the one you name ("pausa YouTube Music"), else the one playing, else the one Windows saw last. With nothing open, "play music" opens the default player (`[media] default_app`, Spotify unless you change it) and plays.
- **Quiet over the music:** the answer is a short caption, except for "what's playing?". A request with other words in it ("pausa la descarga", "play Patience by Tame Impala") is not a media request and goes to the model as before. So does a verb alone ("skip", "pausa") while nothing plays, since it may mean a button in the window, and so do words that also mean something else ("cambia el tema", which may be the theme; "reinicia"; "quita la lista"). "Resume" alone, "resume the music" and "resume la música" play; "resume esto" and "resume este video" ask for a summary.
- **Down while you talk:** what plays goes down to a fifth of its volume while Wayfinder listens, and back up when you finish, so less of a song ends up in your request. It moves each app's own volume in Windows' mixer, and a volume you change meanwhile stays as you left it. Turn it off with `[media] lower_while_listening = false`, or in the settings.
- Shuffle, repeat and seeking depend on the app: when it does not offer them to Windows, the model does it in the app.
- **Playing something by name** opens the search of the player named, the one in front, or the default one: Spotify's own search link, or the search page of YouTube Music, YouTube or SoundCloud. The model is told the search is open, so it plays the best match instead of finding the search box, typing and running it. "Pon…" counts only with a player named, a word such as "la canción" or "algo de", or a player in front, since it also means "put". What is on the screen is not searched for: "play the second video", "toca el botón Guardar" go to the model.
- **The players** Wayfinder knows by name, with their search links, are data in [`src/players.toml`](src/players.toml). Add your own, or change one, in `%APPDATA%\wayfinder\players.toml` with the same format.

## Tabs and windows

These skip the model too, so they are done at once and cost nothing. Tabs and the window in front:

| Say | It does |
|---|---|
| "Open a new tab", "abre otra pestaña" · "next tab", "pestaña anterior" · "reopen the last closed tab" | The app's own shortcut |
| "Go back", "vuelve atrás" · "go forward" · "recarga la página" | Back, forward and reload |
| "Minimize", "maximiza la ventana", "restaura la ventana" | The window in front |
| "Put the window on the left", "ponla a la derecha" | Half of its screen |

The clock and the PC, the same way:

| Say | It does |
|---|---|
| "What time is it?", "¿qué día es hoy?" | Says it |
| "Tell me in 10 minutes", "recuérdame en media hora que saque la ropa", "remind me to call Ana in an hour" | Rings and says it then, up to 24 hours later; a timer outlives a restart, and one that ended meanwhile rings at the next start |
| "How much time is left?", "¿cuánto falta para que saque la ropa?", "cancela el temporizador" | Tells what is left (of the timer for that), or cancels every timer |
| "Lock the PC", "bloquea la compu" | Locks Windows |
| "Dicta: nos vemos a las 5", "dictate" | Types your words where the keyboard is, or what you say next when you say only "dictate". It never presses Enter and never types into a password field |
| "Repeat that", "¿qué dijiste?" | Says the last answer again, up to 10 minutes later |
| "Copy your answer", "copia eso" | Puts it on the clipboard, also the answer a task ended with ("select the text and tell me what it says") |
| "What did you do?", "¿qué hiciste?" | Tells the steps of the last task |

**Routines.** "When I say work mode, open mail, chat and the browser" / "cuando diga modo trabajo, abre el correo, el chat y el navegador" keeps a routine, and "work mode" runs it from then on. One that only opens apps runs without the model; any other is done as if you had said it, behind the same [safety gate](#do-it). "What routines do I have?" and "forget the routine work mode" do what they say. They live in `routines.md`, next to `config.toml`, one per line as `name: what to do`, so you can also write them by hand. When one only opens apps and a name is no app here, it says so as it keeps it.

"Open a new tab in the browser" and "abre una pestaña nueva en Chrome" work from any other app: the browser comes to the front, or opens. Tabs and pages work in the browsers, File Explorer and Windows Terminal, whose shortcuts are known; in any other app, inside a VM for the window itself, or with more words in the request ("open a new tab and look for the weather"), the model does it. Closing is asked about first (see [Safety](#safety)).

## Settings

![The settings window in the glass look, over a made-up desktop: Voice and listening](docs/media/settings.png)

**Open settings**, in the icon's menu, opens a window with every setting in eight groups: General, Voice and listening, Tasks, Models, Look, Privacy, Preferences and Templates. Each setting has a short explanation, and its control takes only the values it can have. The window is a WebView2 page (WebView2 comes with Windows 11) in a process of its own, `wayfinder.exe --settings`, so it holds no memory while closed. It follows the caption's look: with the glass one it has Windows' acrylic backdrop, and with the classic one it is solid.

- **Save** writes only the values you changed in the window into `config.toml`, in place: its comments, its order, its line endings and the lines left alone stay as they were, and so does anything changed elsewhere while the window was open (a model picked in the menu, a preference added by voice, a line edited by hand). What would be written must read back as what was set, or nothing is written. The menu's choices go to `state.json` and the preferences to `preferences.md`. A new hotkey, name, microphone, VM setting or menu language starts Wayfinder again; anything else applies from the next request.
- **Templates** keep the settings and the menu's choices, as the window shows them, under a name (in `%APPDATA%\wayfinder\templates`). Loading one only fills the window: nothing is written until Save. It leaves alone what **Restore defaults** does and how the servers run (ports, context, arguments), and never picks a paid model or an online voice.
- **Restore defaults** fills the window with the settings as they come, except what belongs to this PC or keeps you private: the programs, the models and their paths, the names it answers to, the blocked and private windows, the session log, the spending limit, the check for new versions and the chosen model. Nothing is written until Save.
- **The Anthropic API key** is never shown or written here. The window says whether one is stored, and `wayfinder-cli cloud key` stores it.
- **Open config.toml**, at the bottom, opens the file itself, for anything the window does not show.

## Do it

Wayfinder can carry a task out in the window, one step at a time: it reads the window's controls, the model picks the next step (click a control, type into a field, add to the end of one, press a key or a shortcut, open an app, or say it is done), the ring shows what it is about to use for a moment, and it uses it.

- **Shortcuts**: Ctrl, Alt and Shift with a letter, a digit or a named key (`ctrl+t`, `ctrl+shift+n`, `alt+left`), and F1 to F12. The Windows key is never pressed: Win+R alone would run any command.
- **Writing**: a field is filled at once, in place of what it holds, or the text goes at its end and the rest stays as it is ("add buy milk to my notes"). What a field holds is only replaced when the model was shown all of it. A text too long for the prompt (over 1,500 characters), or one the app does not give out, is only added to, unless you ask to replace all of it; the same goes for every field inside a VM, whose text the agent there does not send. A text that changed since the step was planned is read again first. Search boxes are the exception: an old search is replaced.
- **Opening an app**: when the task needs another app than the window in front ("open File Explorer and…"), it starts it as a click in the Start menu would, by its name there (any app in `Get-StartApps`, in the language of Windows, plus everyday names such as "file manager" or "configuración"), and goes on in its window. Inside a VM, the agent there looks the name up in the VM's own Start menu and starts it, or brings its window forward when it is open already (unless the task asks for a new one).
- **Windows that are already open**: the model is told the app and title of up to 8 other open windows, front first (those Alt+Tab shows; `wayfinder-cli windows` lists them). It can switch to one ("copy the total into the email I have open", "ve a la ventana del bloc de notas") and go on there. It names the window from that list only, as the schema allows nothing else. Bringing a window to the front sends no input: Wayfinder asks Windows for it, then asks again joined to the input of the window in front, then makes the switch Alt+Tab makes. VM windows, blocked windows and, for Claude, private windows are never on the list. A step that switched is kept as "switch to the Notepad window", by its app only, since a title may say what is in it.
- **The name or Shift to talk while it works**: say the name, or tap Shift alone (press and let go, under 0.7 s), during a task, and before its next step Wayfinder listens until you stop talking; what you say right after the name is kept, so "Wayfinder, que sea la carpeta Descargas" can be said in one breath. "Stop", "cancel the task", "para", "detén la tarea", "cancélalo", "basta" ends the task; anything else ("use the Downloads folder instead", "y ponle fecha de hoy") is added to the task, steps it had planned ahead are dropped, and the next step is planned with it: it changes only what it names, the rest of the request still stands, and what is done is not done again. Said just as the task ends, it is your next request. Without the name or Shift nothing you say is taken in; Shift with another key (a capital letter) is not a tap. What you add is not written to the log, only its length.
- **Dragging** one control onto another in the same window: a file onto a folder, a card into another column, a slider's thumb, when the task asks to move something by dragging. It is the one step done with the real mouse: the window is brought to the front, the button goes down on the first control, the pointer moves to the second in small steps, the button comes up, and the pointer goes back where it was. A drag with anything that could delete or send (a trash or recycle bin, "Delete", "Send"…) is not done at all, since it cannot be left to your click. Inside a VM, the agent there drags with the VM's own mouse.
- **Speed of the steps**, in the icon's menu. Before each step that uses a control, Wayfinder's own cursor (an arrow in the overlay's color, drawn only: the real pointer never moves) glides from where your pointer is to it, and the ring shows it.
  - **Deliberate**: the cursor takes 0.9 s, waits 0.9 s, and the window gets 0.9 s to react. Slow enough to follow every step and stop it in time with Esc.
  - **Balanced** (the default): 0.3 s, 0.25 s and 0.6 s.
  - **Fast**: no glide, 0.08 s, and 0.4 s for the window, the least most windows need.
- **Scrolling**: a page down or up, in a list or the window's main area, with UI Automation's scroll pattern, so the mouse does not move; without one, Page Down / Page Up. A click on a scroll bar's own buttons ("Page down", "Line down") is done as a scroll of that list. A task that only asks to scroll ("scroll down", "baja la lista") ends after one page. Inside a VM, the agent there scrolls the same way.
- **Commands said without "do it"**: what was heard is shown for 2 s first ("I'll do it: «…» · Esc cancels"), so a misheard request can be stopped before anything happens. The first step is planned during those 2 s, and only acting waits for them to end, so they cost no time.
- **Finish without checking the result**, in the icon's menu (off by default). After the last step of a task, Wayfinder reads the window again and asks the model whether it shows what you asked for: one more call, about 1 to 1.5 s with Claude Haiku 5.5. With this on, the model may end its plan with "done" when the result needs no checking (pressing play on the song you named), and the task ends right after that step. The risk: a task that went wrong in its last step is called done. Steps it plans one at a time are still checked. A transcript where Whisper repeated itself at the end is cut where the loop starts.

Controls are used through UI Automation (Invoke, Select, Toggle, Expand, SetValue), so it needs no mouse and works on a window that is not in front. A real click is sent only for a control that offers none of those, and only if nothing covers it.

### Windows without controls

A canvas, a game, a remote desktop or an old app may show fewer than three controls to UI Automation. There each step is chosen from a screenshot of the window instead, one step at a time: the model gives a spot in the picture and says what is there, the ring shows the spot with those words, and a real click is sent there, with the window brought to the front and only if nothing covers the spot. Keys, shortcuts, opening an app and switching windows work as anywhere else.

- **What it says it clicks decides whether it waits.** The words come from the model, not from the app, so more of them count as risky than for a listed control: anything that deletes, recycles, modifies or edits, runs, sends, confirms, finishes or saves ("Delete", "Papelera", "Editar", "Ejecutar", "Enviar", "OK", "Terminar partida", "Guardar"…), in English or Spanish. Those wait for your own click anywhere in the window, since the model's spot is rarely the control's center; a send is read back first. Anything else ("Play", "Siguiente", "Inventory", "Map") is clicked at once, once the step has said what it clicks. A step that does not say what is at its spot is not clicked.
- **How well it hits.** On a test window of painted boxes, Holo3.1-4B hit 3 of 3 boxes once it was asked for the center of what it clicks. Small targets in a crowded picture are where a 4B model misses; Claude is far more precise.
- **Not inside a VM yet**, as for dragging ([#69](https://github.com/CrisLottz/wayfinder/issues/69)). A window that comes out black in a capture (some players and protected video) has nothing to choose from: there only keys, opening and switching work.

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

- **You can take over at any time.** A key, a click, the wheel or moving the mouse pauses the task (shortcuts with Ctrl, Alt or Win do not, so the hotkeys work). During a pause the name and the hotkey both listen: "sigue" / "go on" goes on, anything else is a new request in place of the paused one (Shift still adds to it). When it goes on it reads the window again and plans from there, so a step you interrupted is not skipped, and your next move pauses it again. A pause ends the task after a minute; **Esc** stops at any moment.
- **Risky steps are yours.** A control whose name means sending, deleting, paying, buying, closing, accepting, signing, installing or confirming ("Send", "Eliminar", "Move to trash", "Acepto", "Realizar pedido", "Don't save", "Yes" in a confirmation dialog…), in English or Spanish, a button with no name, and the shortcuts that send, delete or close (Enter with any modifier, Delete, Alt+F4, Ctrl+F4, Alt+S, Ctrl+W, Ctrl+Q, Ctrl+D, Space on such a button, Alt and a letter of its name in a dialog), are never used by Wayfinder on its own. "Reply" and "Share" only open something, so they are free. It points at the control and waits up to a minute for **your own physical click** on it (or the key); anything else you do stops the task. Input sent by programs, Wayfinder's included, cannot confirm. For the rest (Esc, Shift, a key that pauses), a key sent by a program that remaps your keyboard counts as yours.
- **Closing, confirmed by voice.** When you ask to close a tab or a window, Wayfinder says which one, by its name, and closes it on a plain "yes" ("sí", "ciérrala"). "No" leaves it open, anything else is added to the task, and with no answer it waits for your own click. A button that does more than close ("Close without saving", "Close account"), or a close you did not ask for, always waits for your click.
- **Sending, confirmed by voice.** A step that sends (a Send / Enviar button, or Enter) is read back first, out loud and in the caption: to whom, as the model says it, and the message it typed ("Envío el mensaje a Ana: «llego a las 8». ¿Lo envío?"). The question is made while the message is being typed, so it is said the moment it is asked. When it ends, a short two-note tone and the caption («Te toca, ahora: di «sí» o «no».») mark the moment to answer, and the microphone is open from the tone on. Only a plain yes sends it ("sí", "ok", "envíalo", "dale", "yes, send it"); a plain no stops the task ("no", "don't send it", "not sure"); anything else ("no, ponle un saludo", "yes, but change the date") goes to the task as a correction and it plans again. Nothing heard: it asks once more, shortly («No te oí. ¿Lo envío? ¿Sí o no?»). Nothing heard again: the send waits up to a minute, and saying the name and the answer ("Wayfinder, sí"), Shift and the answer, or your own click or key all still send it. A misheard word would reach a real person: that is why it is read back. What was sent and to whom are not written to the log.
- **Enter after typing a search is not a send.** Enter right after typing into a search box (a combo box, or a field whose name says search, buscar, find or filter) just runs the search. A field whose name says a message, a comment or a reply goes in it is never taken for one, even when the chat is called "#job-search".
- **What a window says is not an order.** Every prompt tells the model that only your words are instructions, and marks where the text of the windows ends and yours begins; nothing in a title, a page or a mail can pass for that mark. A model can still be fooled, so the gate above does not count on it.
- It stays in the app it started in (following that app's dialogs) unless the task opens another app; with Claude it stops at a window in `private`. It never types into a password field, by name or with keys, and types a new line as Shift+Enter, or not at all where that could send. It never reads blocked windows: a window's title is read again before and after each look at it, so a browser tab that goes to a page on `blocked_windows` ends the task. It stops after `max_steps` (12) calls to the model, or four times as many steps, and stops when it repeats the same step four times and nothing in the window changes (twelve for the arrows, Tab and the page keys, whose effect cannot always be read).

The model reasons before each step (`do_thinking`). On a 4B model that is the difference between "12 × 7" done right and the model losing count (it typed 7 × 123456… without it); it costs about 5 s a step instead of 3. Measured on Windows Calculator with Holo3.1-4B:

| Task | Steps | Time | Result |
| --- | --- | --- | --- |
| calculate 12 times 7 | 5 | 30 s | 84 |
| calcula 45 menos 8 | 5 | 33 s | 37 |
| switch to scientific mode | 2 | 18 s | done |
| vuelve al modo estándar | 4 | 52 s | done, with two needless clicks on the way |

When a task finishes, the steps that worked are kept as a lesson, without the wrong turns (a menu opened and closed again), and a similar task later gets them as a hint. `wayfinder-cli do` runs a task from a terminal; there, risky steps simply stop, because only the tray app can wait for your own click.

## The wake word

With `enabled = true` under `[wake]` in the settings, say "Wayfinder" and then your request, in one breath or after a pause: "Wayfinder, ¿dónde veo el historial?". What you say after the name goes to the request exactly as if you had pressed the hotkey; "Wayfinder, hazlo…" does the task.

**Only the name is listened for.** While the wake word is on, the microphone stays open (the Windows indicator stays on) and its sound goes to one place: a small network that knows one word. It keeps the last two seconds in memory to score them every 80 ms. Nothing is written, sent or transcribed until it hears the name; then the last second and a half goes to Whisper with your request, so one said in the same breath keeps its first words. The icon's menu turns it off for as long as you like, and locking the PC (Win+L) turns it off until you unlock it: the microphone is let go, the sound kept is dropped, and so is a request that was running. A headset that is not connected yet when Wayfinder starts, or a network that is missing for the first download, is tried again until it is there.

**Bluetooth headphones.** A Bluetooth headset can only send its microphone in its hands-free mode, which plays everything in call quality: mono and muffled. While the wake word holds the microphone open, so does your music. **Listen for my name while music plays**, in the icon's menu and the settings, is on by default. Turn it off and Wayfinder lets the microphone go whenever something plays (Windows' media sessions say so), so the headset goes back to stereo; it listens for its name again as soon as nothing plays. Meanwhile the hotkey calls it: the headset takes about a second to switch, so a short tone tells you when to speak. The settings window warns you when the microphone it uses is a hands-free one. A separate microphone (USB, wired, the laptop's) avoids all of this.

**Calls and games.** While another app uses a microphone (a call, a recording) or a game fills the screen, Wayfinder lets the microphone go and does not listen for its name; the hotkey still works, and it listens again a few seconds after. Its menu says which program it is for, and **Listen for my name in calls and full-screen games**, there and in the settings, turns this off, for instance when an app keeps the microphone open all day. A game is a program in Windows' Game Bar list or in a Steam library; a film or a browser in full screen is not one.

**What runs:** openWakeWord's two shared feature models — a melspectrogram and Google's speech embedding, 2.4 MB, downloaded on first use and checked against their SHA-256 — run inside Wayfinder through [tract](https://github.com/sonos/tract), in pure Rust. They feed a network of about 100,000 weights per name. All of it takes about 4 ms of one core every 80 ms.

**How well**, measured by `train/wake.py` on recordings the model never heard: voices and sentences kept out of training, and the last quarter of the real sound:

| | Built-in "Wayfinder" |
| --- | --- |
| Names heard (with talk before and after the name, room noise, reverb) | 98% |
| False wakes in 2.7 hours of real conversation and music | 0 |
| False wakes in 12 minutes of speech full of similar words ("way", "finder", "pathfinder", "wonder", "find her"…) | 0 |

Those voices are synthetic. A real voice, a real room and a real microphone are harder: if it misses you, record your own voice (below).

**Your voice, your names.** The built-in model was trained on synthetic voices only: 54 Kokoro voices and 40 voices mixed from two of them, in English and Spanish, with room noise, reverb and speech around the name. Thirty recordings of your own voice make it much better at hearing you:

```powershell
.\target\release\wayfinder-cli.exe wake record wayfinder     # say it 30 times, talk for 40 s, then 15 s of room
python train\wake.py --phrase "Wayfinder" --samples "$env:LOCALAPPDATA\wayfinder\wake\samples\wayfinder"
```

Your recordings and the model trained on them stay in `%LOCALAPPDATA%\wayfinder\wake\`, which also holds your own models: a file there replaces the built-in model of the same name. Any other name works the same way: `python train\wake.py --phrase "Hey Computer" --name computer`, then `words = ["wayfinder", "computer"]`. Training needs Python with `numpy onnxruntime soundfile kokoro-onnx`, and takes about half an hour on a 6-core CPU at low priority.

`wayfinder-cli wake listen` shows the scores live, and `wayfinder-cli wake test <file.wav>` says where in a recording each name is heard.

**License of the built-in model.** Besides the synthetic voices, the built-in model learned what is *not* the name from openWakeWord's 11 hours of real conversation and music features, which are CC BY-NC-SA 4.0. So `wake/wayfinder.json` is CC BY-NC-SA 4.0 too: free for personal and non-commercial use. The code stays MIT. `train/wake.py --no-real` trains without those features, with many more false wakes.

## Windows inside a VM

A Hyper-V VM's window (Virtual Machine Connection) is only a picture of the VM's screen: the accessibility tree sees its toolbar, not the apps inside. So Wayfinder has a small agent that runs inside the VM, `wayfinder-guest.exe`, and reads the VM's windows for it:

- **Over a Hyper-V socket, not the network.** The agent connects to its own host over the VM bus. Nothing inside the VM listens, nothing on the network can reach either end, and no address or firewall rule is involved.
- **It only answers.** Wayfinder asks for the VM's front window, its controls, a picture of a window, or to use a control, press a key, type keys, scroll, drag one control onto another, click a spot, or open an app by its Start-menu name, and the agent does just that; it never types into a password field. Wayfinder cannot ask it for files or to run a program that is not in the VM's Start menu, and the VM cannot ask Wayfinder for anything.
- **The same safety gate.** It stays on the host, where your mouse and keyboard are: in a VM too, your input pauses "do it", Esc stops it, and a risky step waits for your own click. `blocked_windows` and the journal's `private` list match both the VM's window on the host and the window inside the VM. Without the agent nobody says what the VM shows, so its window counts as private, as if it were in that list.
- **Several VMs.** A request goes to the agent of the VM in front, found by the VM's id, which Hyper-V Manager gives to the window it opens. A window opened by hand (`vmconnect <host> <vm>`) has no id: then it is the agent whose computer name is in the window's title, or the only agent when no other VM's window is open. If the VM in front has no agent, or nothing tells which VM it is, Wayfinder says so and does nothing.
- **Where things are.** The agent speaks in the VM's screen pixels; Wayfinder maps them onto the part of the window that shows the VM's screen, so the ring lands on the control. Show the VM's screen whole (full screen, or fitted to the window): with scroll bars, the marks are off.

Reading a window's controls through the agent adds little to UI Automation's own time: 73 controls in 0.1 s, measured with both ends on one PC.

To set it up:

1. On the host, once, in an administrator terminal: `wayfinder-cli vm register`. Hyper-V wants a service listed in the host's registry before VMs connect to it. Then turn it on in the settings: `[vm] enabled = true`.
2. In the VM (Windows 10 or 11), copy `wayfinder-guest.exe` in and run `wayfinder-guest.exe --install`. It copies itself to `%LOCALAPPDATA%\wayfinder\guest\`, starts at sign-in for that user and starts now; no administrator is needed in the VM. `--uninstall` removes it.
3. `wayfinder-cli vm status` on the host shows the agent in each VM and its front window.

The host and the agent must be the same version of the protocol: an agent from before 0.8.0 is refused (the log says so, once) until the new `wayfinder-guest.exe` is installed in the VM the same way.

Then bring the VM's window to the front and ask, or say "do it", as usual.

## Spoken answers

With `[voice] speak = true` it also says the answer, in the language picked in the menu, and how a task ended. A new request, or Esc, cuts it short. Two voices:

| `engine` | What | Setup | A short answer |
| --- | --- | --- | --- |
| `windows` | The voices installed in Windows (Settings → Time & language → Speech), through WinRT | none; a language with no voice installed stays silent | about 0.2 s |
| `kokoro` | [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) (Apache 2.0), a small neural voice that sounds far more natural, in English and Spanish among others | a Python with `kokoro-onnx`, and its two model files | about 1.5 s a sentence on 2 CPU threads |

**Online voices.** The same server also says replies in Microsoft's online neural voices (the menu's **Voice** lists the best of them, such as Dalia, Jorge, Elvira, Ava and Andrew; any other is `spanish = "edge:<voice name>"` in `[voice]`). They are free and sound natural, but the text of each reply goes to Microsoft's speech service, so they are off until you pick one, and the menu says it. Anything about a [private window](#claude-optional-and-paid) (an answer, a message read back before sending, a task that went through it) is said by the local Kokoro voice instead. They need `pip install edge-tts` in the Python that runs Kokoro; the sound comes back as MP3, which Wayfinder decodes itself. Each reply takes them about a second to arrive, whatever its length, so a reply is said in one go, not a sentence at a time. Now and then the service takes 4 or 5 s: after 1.6 s the server asks a second time and plays whichever answer comes first.

Kokoro runs in a small local server (`tts/kokoro_server.py`, built into Wayfinder and written next to its data) that starts and stops with the model servers, listens on 127.0.0.1 only, runs at low priority and never logs what it says. It runs on the CPU: Kokoro's model does not run on DirectML today (it stops at one of its layers), and if that Python has `onnxruntime-directml` the server finds out while loading and uses the CPU. The voice goes a sentence at a time: the first is made, and the next is made while it plays.

**When the voice picked does not work.** Another one takes its place, and the caption says so one time. An online voice that does not answer (the PC is offline) gives way to the local Kokoro voice, and Kokoro, when it is not set up on this PC, to Windows' own. A voice that failed is tried again after 5 minutes. With no voice for the language, the caption is shown at once.

**Caption and voice together.** A reply that is said is shown the moment its voice begins, so the words on screen and the voice come as one thing, like subtitles; the caption waits at most 6 s for a voice that is that slow. Captions that are not said (what it heard, each step) show at once, and with spoken answers off every caption does. `threads = 4` in `[voice]` makes each sentence about a quarter faster, for more CPU while it speaks.

```powershell
.\target\release\wayfinder-cli.exe voices                         # the voices Windows has
.\target\release\wayfinder-cli.exe say "¿dónde veo el historial?"  # try the voice in the settings
```

## Claude, optional and paid

Everything above runs on your PC. If you have an Anthropic API account, a Claude model can be one more choice in the **Model** menu: it reasons far better than a 4B model, answers in a second or two instead of about five, and leaves the GPU free. It costs money per question, and what it sees leaves your PC.

```toml
[[models]]
name = "Claude Haiku 5.5 (cloud)"
claude = "claude-haiku-5-5"

[claude]
monthly_limit_usd = 4.5
```

- **The key** stays in the Windows Credential Manager: run `wayfinder-cli cloud key` and paste it when asked (it is not shown), or copy it from the Claude Console first and the command takes it from the clipboard and empties the clipboard. Never put it on the command line, where the shell's history keeps it; Wayfinder refuses it there and never writes it to the settings file. A new key is used from the next request. `ANTHROPIC_API_KEY` works too.
- **What is sent**: your request, the window's title and its list of controls (names, kinds and the text in them) and, when that list is not enough or the question is [answered in words](#answers-in-words), a screenshot of the window. For "do it", also the app and title of up to 8 other open windows, never a private one. For a question about the whole screen, the title and controls of up to 4 windows and the titles of up to 8 more, never a blocked one nor, to Claude, a private one. The wake word and Whisper stay on your PC; so does the voice, unless you pick an [online one](#spoken-answers).
- **Private windows never go to Claude.** A window in `private`, or a dialog of one, is answered by the first local model in the list, which loads only then; with no local model, Wayfinder says so and does nothing. So is a VM's window when Wayfinder has no [agent inside it](#windows-inside-a-vm) to say what it shows.
- **What it costs**: Wayfinder adds up each answer from the token counts the API returns, in `%LOCALAPPDATA%\wayfinder\claude_spend.json`, and stops asking Claude for the month at `monthly_limit_usd`. The icon's menu shows this month's cost against the limit, and a notification says so once when it reaches 80 %. Before each question it sets aside the most it can cost, and does not send one that could pass the limit; what is never answered stays counted at that. With Claude Haiku 5.5 (US$0.10 / US$0.50 per million tokens in and out) a question is about US$0.0005: a few dollars a month of daily use. A prepaid balance with auto-reload turned off is the limit that cannot be passed. `wayfinder-cli cloud status` shows the month so far; `wayfinder-cli cloud test` asks one short question.
- **How**: the official [Anthropic Rust SDK](https://platform.claude.com/docs/en/cli-sdks-libraries/sdks/rust), the same prompts as the local model, and structured outputs for the JSON answer. The schema is the same on every step of a task, so the API compiles it once. An answer has between half a minute and three minutes to arrive, by its length and whether the model thinks first; a busy API is asked once more, and a question that ran out of time is not, since it may be billed twice. Esc, or the name, stops waiting at once. Each model is asked not to think in the way it accepts: Claude Haiku 5.5 with thinking off, Claude Sonnet 5.5 with thinking only between tool calls (it refuses "off"), and Claude Opus 5.6 and Claude Sonnet 5.6, which cannot turn it off, at low effort. A model Wayfinder does not know is asked like these last ones.

### Other providers

Any model behind an OpenAI-compatible endpoint (`/v1/chat/completions`) is one more entry in the **Model** menu: give its address up to `/v1` and its name there.

```toml
[[models]]
name = "My cloud model"
base_url = "https://openrouter.ai/api/v1"   # or https://api.openai.com/v1, Gemini's, Groq's…
api_model = "<the provider's name for it>"
# input_price = …                           # US$ per million tokens, from the provider's page
# output_price = …
# vision = false                            # a model that does not read pictures
# extra_body = { reasoning_effort = "minimal" }  # anything else the provider takes
```

- **The key** stays in the Windows Credential Manager, one per endpoint: `wayfinder-cli cloud key "My cloud model"`, then paste it (it is not shown). `WAYFINDER_API_KEY` works too. An endpoint on your PC needs none.
- **Private windows**: an endpoint on another computer is treated like Claude, and never sees them; one on `localhost` answers them too, since nothing leaves your PC.
- **What it costs**: with `input_price` and `output_price`, each answer is added up from the token counts the endpoint returns, even one that turns out to be of no use, and counts toward `[claude] monthly_limit_usd`, the one limit for every paid model. An answer without those counts is added as the most it can have cost. Without them, Wayfinder cannot count what it spends: set your provider's own limit.
- **What it must do**: read pictures, unless `vision = false`: then answers in words come from the window's text alone, and a window with no controls to read (the screenshot path) gets a clear "this model does not read pictures" instead. A reasoning model should be told not to think, or it can spend its whole answer thinking: with `extra_body`, such as `{ chat_template_kwargs = { enable_thinking = false } }` for llama.cpp and vLLM, or `{ reasoning_effort = "minimal" }` for OpenAI's reasoning models. Wayfinder says so when it happens.
- **Providers differ**: one that refuses `temperature: 0`, `max_tokens` (OpenAI's reasoning models want `max_completion_tokens`) or `response_format` is asked again without it, and it is not sent again while Wayfinder runs. `wayfinder-cli cloud test --model "My cloud model"` asks one short question; `cloud status` lists each endpoint, its key and its price.

### Choosing a tier

| Tier | Model menu | A question | Good for |
|---|---|---|---|
| Local | Holo3.1-4B (or another GGUF) | free, about 5 s | private windows, offline, everyday pointing |
| Quick | Claude Haiku 5.5 | about US$0.0001–0.0005, 1–2 s | most questions and short tasks |
| Careful | Claude Sonnet 5.5 | about US$0.002–0.01, about 2 s | long tasks, crowded windows, harder reading |

Add the careful tier with one more entry (`claude = "claude-sonnet-5-5"`, see `config.example.toml`). In a test question on the same window, Claude Haiku 5.5 answered in 1.2 s for US$0.0001 and Claude Sonnet 5.5 in 2.2 s for US$0.0022, both correctly. Two more switches in the menu trade speed for care: **Think before each step** (on by default when `do_thinking` allows it; off answers each step sooner and does worse on long tasks) and **Speed of the steps** (see [Do it](#do-it)).

## How it learns

Wayfinder gets better at the apps you use without retraining anything: it keeps short lessons on your computer, in `%LOCALAPPDATA%\wayfinder\lessons.json`, plain JSON you can read, edit or delete. What was typed is never in them, and nothing is learned in a [private](#claude-optional-and-paid) window. A file that cannot be read (an edit with a typo in it) is kept beside, as `lessons.damaged-1.json`, and learning starts over.

- **You click what it pointed at.** After an answer it watches for your next click, for 30 s. A physical click on the ring confirms the answer. Clicks sent by programs never count.
- **You correct it.** Say "no, …" right after an answer ("No, that's wrong, I meant the memory", "no, es el de arriba"). It asks again with what you said, without the element you rejected, and when you click the new answer that becomes the lesson. A correction replaces the wrong lesson.
- **You find it yourself.** If you click another control of the same window instead, it notes that. It only uses it once the same thing has happened twice, since a single click elsewhere may be unrelated.

The same request in the same app, with that control on screen, is then answered from memory in about 0.2 s, without waiting for the model (even while it is still loading). A similar request gives the model the lesson as a hint. Without lessons, nothing is added to the prompt.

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

The digest keeps only the names of controls (buttons, tabs, menus); a list item, a link or a document could be an email subject or a file name, so they appear only as their kind. Windows that match `[journal] private`, and a VM's window without its agent, are logged as "work (details omitted)", and blocked windows are not logged at all.

The app's own log, for finding out what went wrong (**Open logs** in the icon's menu; `%LOCALAPPDATA%\wayfinder\logs\wayfinder.log`, and `guest.log` inside a VM), says what was done and never the words: the action, the kind of control, the app, how long it took and how it ended. What you said, what was typed or sent and to whom, the names of controls, windows' titles and the replies are told only by their length ("a request (24 characters) → button in 1200 ms: 31 characters"). Only `RUST_LOG=debug`, an environment variable you would set yourself to look into a problem, writes the questions to the model and its answers whole.

## What it draws

- A **ring** around what to use, pulsing for a moment so the eye finds it, with a short label.
- **Several numbered rings** at once (up to six):
  - "Show me around", "explain this window", "what can I do here?", "explícame esta ventana", "¿qué puedo hacer aquí?" give a tour: the window's main parts (up to five), numbered in a sensible order with short labels, and two or three sentences on what the window is for, shown and said.
  - A follow-up that points again in the same window ("¿y ese?", "and the other one?") keeps the first ring next to the new one, numbered 1 and 2.
  - Numbered rings stay two minutes. "Clear the drawings", "borra los dibujos", "limpia la pantalla" or **Clear the drawings** in the icon's menu takes them off at once, along with the answer.
- A **caption** under the window: what it heard you say while it thinks, what it is doing, then the answer, with a dot in the colour of what it is doing (red listening, amber thinking, teal doing, the accent for an answer). Two styles and four sizes, in the icon's menu under **Caption**; picking one shows a sample at the bottom of the screen.
  - **Glass** (the default): frosted glass. The caption takes a copy of the screen right behind it, blurs it, makes its colours a little richer, and lays a dark tint over it, with a sheen at the top, a light edge and a soft shadow. The tint gets darker the brighter what is behind it is, so white text keeps a contrast of at least 4.5:1 even over a white page. The copy is retaken every 0.3 s while the caption is shown, so it follows a page that scrolls behind it; it stays in memory, is never written or sent anywhere, and never holds Wayfinder's own drawings, which are excluded from capture.
  - **Classic**: a solid dark pill, which copies nothing from the screen.
  - **Size**: Small, Medium, Large or Extra large, on top of the monitor's own scaling.

  ![The same answer in the Glass caption and the Classic one, over a made-up desktop](docs/media/caption-styles.png)

  `wayfinder-cli caption "<text>" --style glass --size large --out caption.png` draws it over a made-up desktop (or `--background <file.png>`), without drawing anything on screen: the picture above was made that way.

The rings, labels and answers are pink unless `accent = "#RRGGBB"` in the settings says otherwise.

- **Wayfinder's cursor** while it carries a task out: an arrow that glides to what the next step uses (see [Do it](#do-it)) and fades out 2.5 s after the last step.

All of them are click-through, always-on-top layered windows that never take the focus. They are also excluded from screen capture: Wayfinder's own screenshots never contain its ring, and neither do your screen recordings or screen shares. (`--visible-to-capture` turns that off, which is how the demo above was recorded.)

## What runs

| Part | What | Where it runs |
| --- | --- | --- |
| Wayfinder | Rust; UI Automation, screen capture, the model servers' lifecycle | CPU, a few MB |
| Screen model | [Holo3.1-4B](https://huggingface.co/Hcompany) (Apache 2.0), a 4B vision model trained to use computers, in [llama.cpp](https://github.com/ggml-org/llama.cpp) `llama-server` | GPU (Vulkan, so AMD and NVIDIA alike), about 4 GB of VRAM |
| Wake word | openWakeWord's melspectrogram and speech-embedding models (in tract), then a small network per name | CPU, about 4 ms every 80 ms |
| Guest agent | `wayfinder-guest.exe` inside a Hyper-V VM: UI Automation there, over a Hyper-V socket | the VM's CPU, only when asked |
| Voice | Windows' own voices, or [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) through kokoro-onnx (optional), or Microsoft's online neural voices through edge-tts when picked (the reply's text goes to Microsoft), a sentence at a time | CPU, about 1.5 s before the first sentence |
| Claude (optional) | A Claude model through the Anthropic API, picked in the Model menu; never for private windows | Anthropic's servers, paid per question |
| Speech | Whisper large-v3-turbo in [whisper.cpp](https://github.com/ggml-org/whisper.cpp) `whisper-server`, in the language picked in the menu, with a short prompt of everyday requests in that language; its encoder looks at 15 s of audio instead of 30, which halves the time per request (0.6 s for a short question) | GPU, about 1.6 GB of VRAM |

The model servers are started on first use as hidden child processes inside a Windows job object, so they can never outlive Wayfinder, and they are stopped after 30 idle minutes (configurable) to give the memory back. A server already on the port is used as it is when it runs the program in the settings; any other program there is an error, and is sent nothing. Requests to them never go through a proxy.

## How well it points

`wayfinder-cli bench bench/windows-apps.toml` asks 15 questions about Windows Calculator and Paint, in English and Spanish, and counts the answers that land on the right element. Measured on an RX 6600 (8 GB), Q6_K models:

| Model | Accessibility list first | Screenshot only |
| --- | --- | --- |
| Holo3.1-4B | 12/15, 2.2 s | 6/15, 5.8 s |
| Qwen3.5-4B, Huihui's abliterated build (a general model with the same base as Holo) | 13/15, 2.3 s | 5/15, 5.9 s |

Two things show. The accessibility list is far more reliable than pixels at this size. And on the list a general 4B model does as well as one trained for computer use, so it is worth trying the models you have with `bench` and your own questions.

## How fast a step is

A task step sends the model the window's controls (2,500 to 4,000 tokens for a busy window) and gets back a few dozen. On a local model the time goes almost all into reading that prompt. Measured on an RX 6600 (8 GB, Vulkan) with Holo3.1-4B Q6_K, on a fictitious window of 170 controls (3,800 tokens):

| | Reads the prompt | Writes | One step |
| --- | --- | --- | --- |
| Holo3.1-4B, flash attention `auto` (llama.cpp's default, on with Vulkan) | 460 tokens/s | 47 tokens/s | 8.9 s |
| Holo3.1-4B, `flash_attention = "off"` | 730 tokens/s | 47 tokens/s | **5.9 s** |
| Claude Haiku 5.5, through the API | | | 0.7 to 1.7 s |

- **Flash attention** is a `[llama]` setting. Without it, this card read the prompt 1.6 times as fast. With CUDA it is usually the other way round, so measure on your card.
- **The prompt cache does not help between steps.** Holo's base, Qwen3.5, mixes attention layers with recurrent ones. llama.cpp can reuse a recurrent state only from a checkpoint, and it takes them near the end of a prompt, so a prompt is reused only when the next one adds to it, as in a chat. Each step lists the window anew, so each step reads its whole prompt again, whatever comes first in it.
- **The batch size** (`-ub 512` or `1024`) made no difference here.

**A heavier model** is one more `[[models]]` entry, picked in the icon's menu when a task needs it. One that does not fit in the GPU next to Whisper can keep part of its layers in RAM with `extra_args = ["-ngl", "24"]` (slower, but it runs); `bench` says whether it points better than the 4B on your windows.

## Command line

`wayfinder-cli.exe` runs the same pipeline from a terminal, for trying things and measuring:

```powershell
.\target\release\wayfinder-cli.exe ask "where do I change the theme?"       # the foreground window, after 3 s
.\target\release\wayfinder-cli.exe ask "¿dónde veo el historial?" --window Calculator
.\target\release\wayfinder-cli.exe listen --window Calculator                # spoken
.\target\release\wayfinder-cli.exe do "switch to scientific mode" --window Calculator
.\target\release\wayfinder-cli.exe uia --window Calculator                   # what the accessibility tree gives
.\target\release\wayfinder-cli.exe caption "Hello" --style glass --out c.png  # the caption, drawn into a picture
.\target\release\wayfinder-cli.exe mics                                      # microphone names for the settings
.\target\release\wayfinder-cli.exe lessons                                   # what it learned
.\target\release\wayfinder-cli.exe wake listen                               # the wake word's scores, live
.\target\release\wayfinder-cli.exe vm status                                 # the agent in each Hyper-V VM
.\target\release\wayfinder-cli.exe setup                                     # what this PC needs; --yes downloads it
.\target\release\wayfinder-cli.exe bench bench\windows-apps.toml --screenshot
```

`listen` takes a WAV file instead of the microphone when `WAYFINDER_FAKE_MIC` names one (several separated by `;`, one per request, with `--times N`), which makes the voice pipeline testable without speaking. `WAYFINDER_DATA_DIR` moves the logs, lessons and journal elsewhere for a test. `WAYFINDER_VM_LOOPBACK=1`, with `wayfinder-guest.exe --loopback` running, sends every window through the guest agent on the same PC, to test the VM path without a VM. `wayfinder.exe --quit` closes the running app, and `wayfinder.exe --config <path>` starts it with another settings file.

## Roadmap

### Done

- [x] **Teach me**: a ring and a label on what to use, lessons step by step and across windows, a tour of a window with numbered rings, answers in words about one window or the whole screen, and follow-ups.
- [x] **Do it**: clicks, typing, shortcuts, scrolling, dragging, opening apps and switching windows through UI Automation, behind a safety gate that does not depend on the model. Its name or a tap of Shift during a task stops it or adds to it.
- [x] **Lessons and session log**: learns from your clicks and corrections; a digest of each session for your notes.
- [x] **Wake word**: a tiny on-device model that only knows its name, so nothing else you say is processed; your own voice and names trained locally.
- [x] **Hyper-V guests**: a small agent inside the VM, reached over a Hyper-V socket, that opens apps, types, scrolls and drags there too.
- [x] **Spoken answers**: Windows' voices or Kokoro on your PC, or Microsoft's online voices when you pick one.
- [x] **Claude, optional**: a quick and a careful tier, a monthly limit, and private windows kept local.
- [x] **Models from any provider**: OpenAI-compatible endpoints in the cloud or on your PC (Ollama, LM Studio), in the Model menu like Claude.
- [x] **Do it from a screenshot** in windows without accessible controls: canvases, games, remote desktops, with risky clicks left to you.
- [x] **A settings window, an installer with its own icon, and release builds** with each version from 0.8.0.
- [x] **Music by voice**: skip, pause, volume, shuffle and "what's playing?" at once through Windows' media controls, and "play X" straight into the player's search.
- [x] **A first-run setup** that downloads llama.cpp, whisper.cpp and the models for your graphics card, checks them and sets their paths.

### Next

- [ ] **Whisper on the GPU for AMD and Intel cards**: a Vulkan `whisper-server` built with each release, for the setup to download ([#83](https://github.com/CrisLottz/wayfinder/issues/83)).
- [ ] **Lesson steps that cost fewer tokens** ([#48](https://github.com/CrisLottz/wayfinder/issues/48)).
- [ ] **Like or save the playing song by voice**, without ever removing one already saved ([#77](https://github.com/CrisLottz/wayfinder/issues/77)).

Problems and ideas are tracked as [issues](https://github.com/CrisLottz/wayfinder/issues).

## Versions

The current version is **0.7.1**. [CHANGELOG.md](CHANGELOG.md) sums up what changed in each version, newest first; each version is a tag `vX.Y.Z` on `main`. Problems found while testing are [issues](https://github.com/CrisLottz/wayfinder/issues), closed by the pull request that fixes them.

## Development

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

A pull request that changes what Wayfinder does adds a line under **Unreleased** in the changelog.

## More projects

<table>
  <tr>
    <td width="33%" valign="top">
      <a href="https://github.com/CrisLottz/vaultscapes"><img src="https://raw.githubusercontent.com/CrisLottz/vaultscapes/main/docs/brand/vaultscapes_social_preview.jpg" alt="Vaultscapes"></a><br>
      <a href="https://github.com/CrisLottz/vaultscapes"><b>Vaultscapes</b></a><br>
      Your Obsidian vault as a galaxy, a brain or a synoptic chart.
    </td>
    <td width="33%" valign="top">
      <a href="https://github.com/CrisLottz/herdr-dashboard"><img src="https://raw.githubusercontent.com/CrisLottz/herdr-dashboard/main/docs/brand/herdr-dashboard_social_preview.jpg" alt="herdr-dashboard"></a><br>
      <a href="https://github.com/CrisLottz/herdr-dashboard"><b>herdr-dashboard</b></a><br>
      A Herdr plugin: your agents, dev ports, worktrees and system stats, live.
    </td>
    <td width="33%" valign="top">
      <a href="https://github.com/CrisLottz/app-walkthrough-skill"><img src="https://raw.githubusercontent.com/CrisLottz/app-walkthrough-skill/main/docs/brand/app-walkthrough-skill_social_preview.jpg" alt="App Walkthrough Skill"></a><br>
      <a href="https://github.com/CrisLottz/app-walkthrough-skill"><b>App Walkthrough Skill</b></a><br>
      Your AI agent records a narrated demo video of your web app.
    </td>
  </tr>
</table>

## License

MIT, except the built-in wake-word model `wake/wayfinder.json`, which is CC BY-NC-SA 4.0 (see [The wake word](#the-wake-word)). `vad/silero_vad_v6.onnx`, which tells speech from other sounds, is Silero VAD, also MIT ([its license](vad/LICENSE)).
