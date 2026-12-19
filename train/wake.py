"""Trains a wake-word model for Wayfinder: a tiny network that only knows one name.

    python train/wake.py --phrase "Wayfinder" --out wake/wayfinder.json
    python train/wake.py --phrase "Hey Computer" --name computer --samples <folder of your recordings>

What it does, all on this computer:

1. Synthesizes the name with every Kokoro voice, plus voices mixed from two of them (new
   speakers), at several speeds and spellings, and, for contrast, ordinary sentences, similar
   words and pieces of the name.
2. Strings them into long recordings the way a microphone would hear them: room noise, reverb,
   other speech before and after the name, quiet and loud.
3. Turns them into the features Wayfinder computes while listening: openWakeWord's
   melspectrogram and speech-embedding models, run on 80 ms chunks exactly as the app does. Every
   80 ms step is an example: the name if it ended just before, not the name otherwise.
4. Adds real sound for contrast: openWakeWord's 11 hours of conversation and music, as features.
5. Trains a small network on them, mining the sounds it confuses most, and picks the threshold
   and the number of steps in a row on recordings it has not seen: voices and sentences kept
   apart, and the last quarter of the real sound, counting false wakes per hour.

Your own recordings (`wayfinder-cli wake record`) make it far better at your voice: pass their
folder with --samples. They stay on your computer; the model file holds weights, not audio.

Needs Python 3.10+ with numpy, onnxruntime, soundfile and kokoro-onnx:
    pip install numpy onnxruntime soundfile kokoro-onnx
The Kokoro model (~340 MB), the two feature models (~2.4 MB) and the real-sound features
(~185 MB) are downloaded on first use and checked against their SHA-256.

Licenses: the feature models and the real-sound features come from openWakeWord; the features
are CC BY-NC-SA 4.0, so a model trained with them is too (non-commercial). --no-real trains
without them, on synthetic sound only, and gives far more false wakes.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import unicodedata
import urllib.request
from pathlib import Path

import numpy as np
import onnxruntime as ort
import soundfile as sf

RATE = 16_000
CHUNK = 1280  # 80 ms: one embedding per chunk
CONTEXT = 480  # samples before each chunk that the melspectrogram also sees
CHUNKS = 25  # chunks in a training window
WINDOW = CONTEXT + CHUNK * CHUNKS  # 32,480 samples, about 2 s
MEL_WINDOW = 76  # melspectrogram frames per embedding
FRAMES = 16  # embeddings the classifier looks at (1.28 s)
QUIET = 25  # steps the app stays deaf after a wake (2 s)
STEP = CHUNK / RATE  # seconds per embedding

FEATURE_URL = "https://github.com/dscripka/openWakeWord/releases/download/v0.5.1/"
FEATURE_FILES = {
    "melspectrogram.onnx": "ba2b0e0f8b7b875369a2c89cb13360ff53bac436f2895cced9f479fa65eb176f",
    "embedding_model.onnx": "70d164290c1d095d1d4ee149bc5e00543250a7316b59f31d056cff7bd3075c1f",
}
REAL_URL = "https://huggingface.co/datasets/davidscripka/openwakeword_features/resolve/main/"
REAL_FILES = {"validation_set_features.npy": "a56a8a0f8e0efb91900acc6de4c0cdf4c564842e8475a7d49b36c039e17a690f"}
KOKORO_URL = "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/"
KOKORO_FILES = {
    "kokoro-v1.0.onnx": "7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5",
    "voices-v1.0.bin": "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d",
}
KOKORO_LANG = {"a": "en-us", "b": "en-gb", "e": "es", "f": "fr-fr", "h": "hi", "i": "it", "j": "ja", "p": "pt-br", "z": "cmn"}

# Ordinary speech for contrast: what people say near a computer, in both languages.
SENTENCES_EN = [
    "Where do I change the theme?", "Open the settings, please.", "How do I export this as a PDF?",
    "Can you show me the history?", "I need to find the download folder.", "Let's switch to the scientific mode.",
    "What time is the meeting tomorrow?", "I'll send you the file after lunch.", "Did you see the game last night?",
    "The printer on the second floor is not working again.", "Remind me to call my mother.",
    "Which way is the train station?", "I can't find my keys anywhere.", "Turn the volume down a little.",
    "This window keeps freezing when I scroll.", "We should finish the report by Friday.",
    "My friend found a great place for dinner.", "Where did I save that spreadsheet?",
    "Could you make the font bigger?", "The weather looks nice for a walk.", "I had a weird dream yesterday.",
    "Let me think about it for a minute.", "Okay, now click on the blue button.", "That's not the right menu.",
    "Go back to the previous page.", "How many people are coming tonight?", "Wait, I think I closed the wrong tab.",
    "Search for flights to Madrid.", "Play some music while I work.", "The robot vacuum got stuck under the sofa.",
    "Way too many emails today.", "Find the latest version of the contract.", "Nice, that worked on the first try.",
    "I need a coffee before the next call.", "Let's go through the slides one more time.",
    "Night shifts are really hard on your sleep.", "Somebody left the window open again.",
    "Why is the computer so slow this morning?", "Write down the number before you forget it.",
    "The finder on the camera is broken.", "I'm waiting for the update to install.", "Wait for it.",
    "Way to go, that was fast.", "We found her notebook in the meeting room.", "A wonderful day at the beach.",
    "What a mess of a commute.", "The bot answered all the questions.", "Mind the gap between the train and the platform.",
    "I'll find another way to do it.", "Can you hear me now?", "Okay, let's get started.", "Hey, how are you doing?",
    "Thanks, that's all for today.", "Just a second, someone is at the door.", "Show me where the bookmarks are.",
    "No, not that one, the other one.", "Yes, exactly, that's the one I wanted.", "Let me share my screen.",
    "The wifi password is on the fridge.", "I think the battery is almost dead.",
]
SENTENCES_ES = [
    "¿Dónde cambio el tema?", "Abre la configuración, por favor.", "¿Cómo exporto esto como PDF?",
    "Muéstrame el historial.", "Necesito encontrar la carpeta de descargas.", "Cambia al modo científico.",
    "¿A qué hora es la reunión mañana?", "Te mando el archivo después del almuerzo.", "¿Viste el partido anoche?",
    "La impresora del segundo piso no funciona otra vez.", "Recuérdame llamar a mi mamá.",
    "¿Por dónde queda la estación?", "No encuentro mis llaves por ningún lado.", "Baja un poco el volumen.",
    "Esta ventana se congela cuando bajo.", "Tenemos que terminar el informe para el viernes.",
    "Mi amigo encontró un buen lugar para cenar.", "¿Dónde guardé esa hoja de cálculo?",
    "¿Puedes poner la letra más grande?", "Hace buen tiempo para caminar.", "Anoche tuve un sueño rarísimo.",
    "Déjame pensarlo un momento.", "Bueno, ahora dale clic al botón azul.", "Ese no es el menú correcto.",
    "Vuelve a la página anterior.", "¿Cuántas personas vienen esta noche?", "Espera, creo que cerré la pestaña equivocada.",
    "Busca vuelos a Madrid.", "Pon música mientras trabajo.", "La aspiradora se quedó atorada debajo del sofá.",
    "Demasiados correos hoy.", "Busca la última versión del contrato.", "Qué bien, funcionó a la primera.",
    "Necesito un café antes de la próxima llamada.", "Repasemos las diapositivas una vez más.",
    "Los turnos de noche son durísimos.", "Alguien dejó la ventana abierta otra vez.",
    "¿Por qué está tan lenta la computadora hoy?", "Apunta el número antes de que se te olvide.",
    "El buscador no encuentra nada.", "Estoy esperando que se instale la actualización.", "Espérate tantito.",
    "Qué rápido, buen trabajo.", "Encontramos su cuaderno en la sala.", "Un día maravilloso en la playa.",
    "Qué pesadilla de tráfico.", "El bot contestó todas las preguntas.", "Fíjate bien antes de cruzar.",
    "Voy a buscar otra manera de hacerlo.", "¿Me escuchas ahora?", "Bueno, empecemos.", "Hola, ¿cómo estás?",
    "Gracias, eso es todo por hoy.", "Un segundo, alguien tocó la puerta.", "Enséñame dónde están los marcadores.",
    "No, ese no, el otro.", "Sí, exacto, ese es el que quería.", "Déjame compartir la pantalla.",
    "La contraseña del wifi está en la refri.", "Creo que la batería ya casi se acaba.",
]
# Words that sound like common wake names, or like pieces of them. A word that contains the
# name being trained is left out automatically.
CONFUSABLE = [
    "way", "finder", "find her", "wildfire", "pathfinder", "way further", "waiting for", "wait a minute",
    "Wayne", "wonder", "rangefinder", "white fender", "way fine", "night", "night mode",
    "bot", "robot", "about", "nightly", "night market", "my bot", "light more",
    "fine", "wife", "kind of", "behind her", "reminder", "computer", "hey there", "okay",
    "buscador", "pesadilla", "guay", "fin de semana", "noche", "bote", "robot de cocina", "naipe",
]


def log(*args) -> None:
    print(*args, flush=True)


def data_dir() -> Path:
    if os.environ.get("WAYFINDER_DATA_DIR"):
        return Path(os.environ["WAYFINDER_DATA_DIR"])
    base = os.environ.get("LOCALAPPDATA") or str(Path.home() / ".local" / "share")
    return Path(base) / "wayfinder"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def fetch(folder: Path, url: str, files: dict[str, str]) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    for name, digest in files.items():
        dest = folder / name
        if dest.exists() and sha256(dest) == digest:
            continue
        log(f"downloading {name} ...")
        part = dest.with_suffix(dest.suffix + ".part")
        urllib.request.urlretrieve(url + name, part)
        if sha256(part) != digest:
            part.unlink()
            sys.exit(f"{name}: checksum mismatch, download discarded")
        os.replace(part, dest)


def plain(text: str) -> str:
    """Lowercase letters only, accents removed: to compare names."""
    text = unicodedata.normalize("NFD", text.lower())
    return "".join(c for c in text if c.isalnum())


# ---------------------------------------------------------------------------------------------
# Signal helpers (numpy only)


def resample(x: np.ndarray, src: int, dst: int) -> np.ndarray:
    if src == dst or len(x) == 0:
        return x.astype(np.float32)
    n = int(round(len(x) * dst / src))
    spectrum = np.fft.rfft(x)
    keep = min(len(spectrum), n // 2 + 1)
    out = np.fft.irfft(spectrum[:keep], n) * (n / len(x))
    return out.astype(np.float32)


def trim(x: np.ndarray, margin: float = 0.03) -> np.ndarray:
    """Cuts the silence before and after speech."""
    frame = RATE // 100
    if len(x) < frame * 3:
        return x
    frames = len(x) // frame
    rms = np.sqrt(np.mean(x[: frames * frame].reshape(frames, frame) ** 2, axis=1) + 1e-12)
    loud = np.nonzero(20 * np.log10(rms / (rms.max() + 1e-12)) > -35)[0]
    if len(loud) == 0:
        return x
    pad = int(margin * RATE)
    return x[max(0, loud[0] * frame - pad) : min(len(x), (loud[-1] + 1) * frame + pad)]


def level(x: np.ndarray, dbfs: float) -> np.ndarray:
    """Scales so the loudest 50 ms is at `dbfs`."""
    frame = RATE // 20
    if len(x) < frame:
        peak = np.sqrt(np.mean(x**2) + 1e-12)
    else:
        frames = len(x) // frame
        peak = np.sqrt(np.mean(x[: frames * frame].reshape(frames, frame) ** 2, axis=1).max() + 1e-12)
    return (x * (10 ** (dbfs / 20) / peak)).astype(np.float32)


def speed(x: np.ndarray, factor: float) -> np.ndarray:
    """Faster (factor > 1) or slower, pitch with it, like a tape."""
    n = max(2, int(len(x) / factor))
    return np.interp(np.linspace(0, len(x) - 1, n), np.arange(len(x)), x).astype(np.float32)


def reverb(x: np.ndarray, rng: np.random.Generator) -> np.ndarray:
    rt60 = rng.uniform(0.15, 0.7)
    n = int(rt60 * RATE)
    t = np.arange(n) / RATE
    ir = rng.standard_normal(n) * np.exp(-6.9 * t / rt60)
    ir[0] = 1.0
    ir /= np.sqrt(np.sum(ir**2))
    size = 1 << int(np.ceil(np.log2(len(x) + n)))
    wet = np.fft.irfft(np.fft.rfft(x, size) * np.fft.rfft(ir, size), size)[: len(x)]
    mix = rng.uniform(0.2, 0.6)
    return ((1 - mix) * x + mix * wet).astype(np.float32)


def band(x: np.ndarray, low: float, high: float) -> np.ndarray:
    spectrum = np.fft.rfft(x)
    freqs = np.fft.rfftfreq(len(x), 1 / RATE)
    spectrum[(freqs < low) | (freqs > high)] = 0
    return np.fft.irfft(spectrum, len(x)).astype(np.float32)


def noise(rng: np.random.Generator, n: int) -> np.ndarray:
    kind = rng.integers(5)
    if kind == 0:  # white
        x = rng.standard_normal(n)
    elif kind == 1:  # pink
        spectrum = np.fft.rfft(rng.standard_normal(n))
        spectrum /= np.sqrt(np.maximum(np.fft.rfftfreq(n, 1 / RATE), 20))
        x = np.fft.irfft(spectrum, n)
    elif kind == 2:  # brown
        x = np.cumsum(rng.standard_normal(n))
        x -= np.convolve(x, np.ones(801) / 801, mode="same")
    elif kind == 3:  # mains hum with harmonics
        f = rng.choice([50.0, 60.0])
        t = np.arange(n) / RATE
        x = sum(np.sin(2 * np.pi * f * k * t + rng.uniform(0, 6.3)) / k for k in range(1, 6))
        x = x + 0.1 * rng.standard_normal(n)
    else:  # fan: low-passed noise
        x = band(rng.standard_normal(n).astype(np.float32), 30, rng.uniform(400, 2000))
    x = np.asarray(x, dtype=np.float32)
    return x / (np.sqrt(np.mean(x**2)) + 1e-9)


def place(window: np.ndarray, clip: np.ndarray, end: int) -> None:
    """Adds `clip` to `window` so it ends at sample `end` (cropped at the edges)."""
    start = end - len(clip)
    a, b = max(0, start), min(len(window), end)
    if a < b:
        window[a:b] += clip[a - start : b - start]


# ---------------------------------------------------------------------------------------------
# Voices


class Voices:
    """Kokoro voices and mixes of two, plus the Windows voices when there are any."""

    def __init__(self, models: Path, cache: Path, threads: int, rng: np.random.Generator, blends: int):
        from kokoro_onnx import Kokoro

        options = ort.SessionOptions()
        options.intra_op_num_threads = threads
        options.inter_op_num_threads = 1
        session = ort.InferenceSession(str(models / "kokoro-v1.0.onnx"), options, providers=["CPUExecutionProvider"])
        self.kokoro = Kokoro.from_session(session, str(models / "voices-v1.0.bin"))
        self.cache = cache
        cache.mkdir(parents=True, exist_ok=True)
        names = sorted(self.kokoro.get_voices())
        self.styles = {n: self.kokoro.get_voice_style(n) for n in names}
        self.lang = {n: KOKORO_LANG.get(n[0], "en-us") for n in names}
        mixable = [n for n in names if n[0] in "abe"]
        for i in range(blends):
            a, b = rng.choice(mixable, 2, replace=False)
            w = rng.uniform(0.3, 0.7)
            name = f"mix{i:02d}_{a}_{b}"
            self.styles[name] = (w * self.styles[a] + (1 - w) * self.styles[b]).astype(np.float32)
            # The language of the first voice: a Spanish-English mix speaks either.
            self.lang[name] = self.lang[a]
        self.names = list(self.styles)

    def say(self, text: str, voice: str, lang: str, rate: float) -> np.ndarray:
        key = hashlib.sha1(f"{text}|{voice}|{lang}|{rate:.3f}".encode()).hexdigest()[:16]
        path = self.cache / f"{key}.npy"
        if path.exists():
            return np.load(path)
        audio, sr = self.kokoro.create(text, voice=self.styles[voice], speed=rate, lang=lang)
        audio = trim(resample(np.asarray(audio, dtype=np.float32), sr, RATE))
        np.save(path, audio)
        return audio


def windows_voices(texts: list[str], cache: Path) -> list[np.ndarray]:
    """The same texts said by the Windows (SAPI) voices installed, at a few rates."""
    if os.name != "nt":
        return []
    cache.mkdir(parents=True, exist_ok=True)
    key = hashlib.sha1("\n".join(texts).encode()).hexdigest()[:12]
    folder = cache / f"sapi_{key}"
    if not folder.exists():
        tmp = Path(tempfile.mkdtemp(dir=cache))
        lines = "\n".join(texts)
        (tmp / "texts.txt").write_text(lines, encoding="utf-8")
        script = r"""
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$texts = Get-Content -Encoding UTF8 (Join-Path $args[0] 'texts.txt')
$n = 0
foreach ($v in $s.GetInstalledVoices()) {
  if (-not $v.Enabled) { continue }
  $s.SelectVoice($v.VoiceInfo.Name)
  foreach ($rate in -2, 0, 2) {
    $s.Rate = $rate
    foreach ($t in $texts) {
      $s.SetOutputToWaveFile((Join-Path $args[0] ("{0:d5}.wav" -f $n)), $fmt); $s.Speak($t); $n++
    }
  }
}
$s.SetOutputToNull()
"""
        (tmp / "say.ps1").write_text(script, encoding="utf-8")
        r = subprocess.run(
            ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(tmp / "say.ps1"), str(tmp)],
            capture_output=True,
        )
        if r.returncode != 0:
            log("Windows voices unavailable:", r.stderr.decode(errors="replace")[:200])
            return []
        os.replace(tmp, folder)
    clips = []
    for wav in sorted(folder.glob("*.wav")):
        x, sr = sf.read(str(wav), dtype="float32")
        if x.ndim > 1:
            x = x.mean(axis=1)
        clips.append(trim(resample(x, sr, RATE)))
    return clips


def read_folder(folder: Path, pattern: str) -> list[np.ndarray]:
    clips = []
    for wav in sorted(folder.glob(pattern)):
        x, sr = sf.read(str(wav), dtype="float32")
        if x.ndim > 1:
            x = x.mean(axis=1)
        clips.append(resample(x, sr, RATE))
    return clips


# ---------------------------------------------------------------------------------------------
# Features: the same computation as src/wake.rs, chunk by chunk


class Features:
    def __init__(self, folder: Path, threads: int):
        options = ort.SessionOptions()
        options.intra_op_num_threads = threads
        options.inter_op_num_threads = 1
        cpu = ["CPUExecutionProvider"]
        self.mel = ort.InferenceSession(str(folder / "melspectrogram.onnx"), options, providers=cpu)
        self.emb = ort.InferenceSession(str(folder / "embedding_model.onnx"), options, providers=cpu)

    def mel_chunks(self, audio: np.ndarray) -> np.ndarray:
        """audio: (B, CONTEXT + k*CHUNK) as int16-scale floats → (B, 8k, 32) frames.

        One piece per run, as the app does: the model clamps its decibels to 80 dB under the
        loudest value of the whole input, so a quiet piece batched with a loud one would come
        out different."""
        b, n = audio.shape
        k = (n - CONTEXT) // CHUNK
        idx = np.arange(k)[:, None] * CHUNK + np.arange(CONTEXT + CHUNK)[None, :]
        pieces = audio[:, idx].reshape(b * k, 1, CONTEXT + CHUNK)
        out = np.empty((b * k, 8, 32), np.float32)
        for i, piece in enumerate(pieces):
            out[i] = self.mel.run(None, {"input": piece})[0][0, 0]
        return out.reshape(b, k * 8, 32) / 10.0 + 2.0

    def embed(self, frames: np.ndarray, ends: list[int]) -> np.ndarray:
        """Embeddings of the 76 frames before each frame index in `ends` → (B, len(ends), 96)."""
        b = frames.shape[0]
        wins = np.stack([frames[:, e - MEL_WINDOW : e, :] for e in ends], axis=1)
        wins = wins.reshape(b * len(ends), MEL_WINDOW, 32, 1).astype(np.float32)
        out = []
        for i in range(0, len(wins), 2048):
            out.append(self.emb.run(None, {"input_1": wins[i : i + 2048]})[0].reshape(-1, 96))
        return np.concatenate(out).reshape(b, len(ends), 96)

    def stream(self, audio: np.ndarray) -> np.ndarray:
        """A long recording → one embedding per 80 ms chunk, as the app computes them."""
        x = np.clip(audio * 32767.0, -32768, 32767).astype(np.float32)
        k = (len(x) - CONTEXT) // CHUNK
        frames = self.mel_chunks(x[None, : CONTEXT + k * CHUNK])
        ends = [8 * j for j in range(10, k + 1)]  # the first embedding needs 76 frames
        out = []
        for i in range(0, len(ends), 512):
            out.append(self.embed(frames, ends[i : i + 512])[0])
        return np.concatenate(out)


# ---------------------------------------------------------------------------------------------
# Examples: windows of 16 embeddings, gathered on the fly from long arrays of embeddings


def gather(frames: np.ndarray, ends: np.ndarray) -> np.ndarray:
    """The windows whose last embedding is at each index of `ends` → (len, FRAMES * 96)."""
    idx = ends[:, None] - (FRAMES - 1) + np.arange(FRAMES)[None, :]
    return frames[idx].reshape(len(ends), FRAMES * 96)


def scores_of(net, frames: np.ndarray, ends: np.ndarray, batch: int = 16384) -> np.ndarray:
    """Scores of many windows, a batch at a time (all at once would not fit in memory)."""
    return np.concatenate([net.score(gather(frames, ends[i : i + batch])) for i in range(0, len(ends), batch)] or [np.zeros(0)])


def step_ends(n: int) -> np.ndarray:
    """The sample where each embedding of a stream ends: embedding e comes from chunk e + 10."""
    return CONTEXT + (np.arange(n) + 10) * CHUNK


def label(n: int, marks: list[int]) -> tuple[np.ndarray, np.ndarray]:
    """Which windows are the name (it ended 20-280 ms before the window's end) and which are
    not (no name ended between 0.3 s after and 0.6 s before the end); the rest are left out."""
    ends = step_ends(n)
    m = np.asarray(sorted(marks) or [-(10**9)])
    # The last mark at or before each end, and the first one after it.
    k = np.searchsorted(m, ends, side="right")
    before = np.where(k > 0, ends - m[np.maximum(k - 1, 0)], 10**9)
    after = np.where(k < len(m), m[np.minimum(k, len(m) - 1)] - ends, 10**9)
    valid = np.arange(n) >= FRAMES - 1
    positive = valid & (before >= 0.02 * RATE) & (before <= 0.28 * RATE)
    negative = valid & (before > 0.6 * RATE) & (after > 0.3 * RATE)
    return np.nonzero(positive)[0], np.nonzero(negative)[0]


# ---------------------------------------------------------------------------------------------
# The classifier: standardize, one hidden layer, a sigmoid


class Net:
    def __init__(self, inputs: int, hidden: int, rng: np.random.Generator):
        self.w1 = (rng.standard_normal((inputs, hidden)) * np.sqrt(2 / inputs)).astype(np.float32)
        self.b1 = np.zeros(hidden, np.float32)
        self.w2 = (rng.standard_normal((hidden, 1)) * np.sqrt(1 / hidden)).astype(np.float32)
        self.b2 = np.zeros(1, np.float32)
        self.mean = np.zeros(inputs, np.float32)
        self.std = np.ones(inputs, np.float32)

    def params(self):
        return [self.w1, self.b1, self.w2, self.b2]

    def score(self, x: np.ndarray, batch: int = 65536) -> np.ndarray:
        out = []
        for i in range(0, len(x), batch):
            xn = (x[i : i + batch] - self.mean) / self.std
            z = (np.maximum(xn @ self.w1 + self.b1, 0) @ self.w2 + self.b2)[:, 0]
            out.append(1 / (1 + np.exp(-np.clip(z, -40, 40))))
        return np.concatenate(out) if out else np.zeros(0, np.float32)


def train(net: Net, sample, steps: int, rng: np.random.Generator, lr=1e-3, l2=1e-4, dropout=0.3, mine=None):
    """`sample(step)` gives a batch (x, y); `mine(step)` is called now and then to refresh the
    pool of hard negatives."""
    m = [np.zeros_like(p) for p in net.params()]
    v = [np.zeros_like(p) for p in net.params()]
    for step in range(1, steps + 1):
        if mine and step % 1500 == 0:
            mine(step)
        x, y = sample(step)
        xb = ((x - net.mean) / net.std).astype(np.float32)
        h_pre = xb @ net.w1 + net.b1
        h = np.maximum(h_pre, 0)
        mask = (rng.random(h.shape) > dropout) / (1 - dropout)
        hd = h * mask
        z = (hd @ net.w2 + net.b2)[:, 0]
        p = 1 / (1 + np.exp(-np.clip(z, -40, 40)))
        dz = ((p - y) / len(y))[:, None].astype(np.float32)
        grads = [xb.T @ ((dz @ net.w2.T) * mask * (h_pre > 0)) + l2 * net.w1,
                 ((dz @ net.w2.T) * mask * (h_pre > 0)).sum(axis=0),
                 hd.T @ dz + l2 * net.w2,
                 dz.sum(axis=0)]
        rate = lr * 0.5 * (1 + np.cos(np.pi * step / steps))
        for k, (p_, g) in enumerate(zip(net.params(), grads)):
            m[k] = 0.9 * m[k] + 0.1 * g
            v[k] = 0.999 * v[k] + 0.001 * g * g
            p_ -= rate * (m[k] / (1 - 0.9**step)) / (np.sqrt(v[k] / (1 - 0.999**step)) + 1e-8)
        if step % 1000 == 0:
            loss = -np.mean(y * np.log(np.clip(p, 1e-7, 1)) + (1 - y) * np.log(np.clip(1 - p, 1e-7, 1)))
            log(f"  step {step}/{steps}: batch loss {loss:.4f}")


def detections(scores: np.ndarray, ends: np.ndarray, threshold: float, consecutive: int) -> np.ndarray:
    """Where the app would wake: `consecutive` steps in a row at or over the threshold, then 2 s
    deaf. Exactly what src/wake.rs does."""
    out, run, quiet = [], 0, 0
    for s, e in zip(scores, ends):
        if quiet > 0:
            quiet -= 1
            continue
        run = run + 1 if s >= threshold else 0
        if run >= consecutive:
            out.append(e)
            run, quiet = 0, QUIET
    return np.asarray(out, dtype=np.int64)


def b64(a: np.ndarray) -> str:
    return base64.b64encode(np.ascontiguousarray(a, dtype="<f4").tobytes()).decode()


# ---------------------------------------------------------------------------------------------


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--phrase", required=True, help='the name, as written: "Wayfinder"')
    ap.add_argument("--name", help="the model's name (default: the phrase in lowercase letters)")
    ap.add_argument("--say", action="append", default=[], help="another way to write it for the voices (repeatable)")
    ap.add_argument("--say-es", action="append", default=[], help="how a Spanish voice would write it (repeatable)")
    ap.add_argument("--not", dest="avoid", action="append", default=[], help="a word that must not wake it (repeatable)")
    ap.add_argument("--samples", type=Path, help="folder of your recordings: wake-*.wav, talk-*.wav, room-*.wav")
    ap.add_argument("--out", type=Path, help="the model file (default: <data dir>/wake/<name>.json)")
    ap.add_argument("--kokoro", type=Path, help="folder with kokoro-v1.0.onnx and voices-v1.0.bin")
    ap.add_argument("--work", type=Path, help="cache of synthesized clips (default: <data dir>/wake-train)")
    ap.add_argument("--minutes", type=float, default=150, help="length of the synthetic training recordings")
    ap.add_argument("--steps", type=int, default=8000, help="training steps")
    ap.add_argument("--hidden", type=int, default=64)
    ap.add_argument("--blends", type=int, default=40, help="new voices mixed from two Kokoro voices")
    ap.add_argument("--no-real", action="store_true", help="train without the real-sound features")
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--seed", type=int, default=7)
    a = ap.parse_args()

    if os.name == "nt":  # stay out of the way of whatever else runs
        import ctypes

        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x4000)

    started = time.time()
    name = a.name or plain(a.phrase)
    rng = np.random.default_rng(a.seed)
    base = data_dir()
    out = a.out or base / "wake" / f"{name}.json"
    work = a.work or base / "wake-train"
    kokoro_dir = a.kokoro or base / "kokoro"
    fetch(base / "wake", FEATURE_URL, FEATURE_FILES)
    fetch(kokoro_dir, KOKORO_URL, KOKORO_FILES)
    if not a.no_real:
        fetch(base / "wake", REAL_URL, REAL_FILES)
    features = Features(base / "wake", a.threads)

    log("voices ...")
    voices = Voices(kokoro_dir, work / "clips", a.threads, rng, a.blends)
    # Kept apart for measuring: about one voice in six, and one sentence in five.
    held_voices = set(rng.choice(voices.names, max(4, len(voices.names) // 6), replace=False))
    spellings = [a.phrase] + a.say
    spellings_es = a.say_es or spellings
    target = plain(a.phrase)

    log("synthesizing the name ...")
    positives: list[tuple[np.ndarray, bool]] = []  # (clip, held out)
    for voice in voices.names:
        held = voice in held_voices
        lang = voices.lang[voice]
        options = [(spellings, lang if lang in ("en-us", "en-gb") else "en-us")]
        if lang == "es":
            options.append((spellings_es, "es"))
        for texts, l in options:
            for text in texts:
                for punct in rng.choice(["", "!", "?", ",", "."], 2, replace=False):
                    rate = float(rng.uniform(0.8, 1.25))
                    positives.append((voices.say(text + punct, voice, l, rate), held))
    sapi = windows_voices(spellings, work / "clips")
    positives += [(c, i % 6 == 0) for i, c in enumerate(sapi)]
    mine_wake = [trim(c) for c in read_folder(a.samples, "wake-*.wav")] if a.samples else []
    mine_talk = read_folder(a.samples, "talk-*.wav") if a.samples else []
    mine_room = read_folder(a.samples, "room-*.wav") if a.samples else []
    # Your recordings: one in five kept apart for measuring.
    yours = [(c, i % 5 == 4) for i, c in enumerate(mine_wake)]
    log(f"  {len(positives)} synthetic clips, {len(mine_wake)} of yours")

    log("synthesizing speech for contrast ...")
    pieces = []
    for sp in spellings:
        words = re.findall(r"[A-Z]?[a-z]+|[A-Z]+(?![a-z])|\d+", sp) or [sp]
        if len(words) > 1:
            pieces += words
        else:
            cut = max(2, int(len(sp) * rng.uniform(0.45, 0.6)))
            pieces += [sp[:cut], sp[cut - 1 :]]
    confusable = [w for w in CONFUSABLE + pieces + a.avoid if target not in plain(w) and plain(w) != target]
    sentences = [(t, "en") for t in SENTENCES_EN] + [(t, "es") for t in SENTENCES_ES]
    held_sentences = set(rng.choice(len(sentences), len(sentences) // 5, replace=False))
    speech: list[tuple[np.ndarray, bool]] = []
    near: list[tuple[np.ndarray, bool]] = []
    en_voices = [v for v in voices.names if voices.lang[v] in ("en-us", "en-gb")]
    es_voices = [v for v in voices.names if voices.lang[v] == "es"]
    spanish = {"buscador", "pesadilla", "guay", "noche", "bote", "naipe"}
    for i, (text, lang) in enumerate(sentences):
        pool = es_voices if lang == "es" else en_voices
        for voice in rng.choice(pool, 2, replace=False):
            l = "es" if lang == "es" else voices.lang[voice]
            speech.append((voices.say(text, voice, l, float(rng.uniform(0.85, 1.15))), i in held_sentences))
    for text in confusable:
        lang = "es" if any(c in text for c in "ñáéíóú") or text in spanish else "en"
        pool = es_voices if lang == "es" else en_voices
        for voice in rng.choice(pool, 3, replace=False):
            l = "es" if lang == "es" else voices.lang[voice]
            near.append((voices.say(text, voice, l, float(rng.uniform(0.85, 1.2))), voice in held_voices))
    speech += [(c, i % 5 == 0) for i, c in enumerate(windows_voices([t for t, _ in sentences[:30]], work / "clips"))]
    # Your free talk, cut into pieces of a few seconds.
    for i, clip in enumerate(mine_talk):
        for j in range(0, len(clip) - RATE, 3 * RATE):
            speech.append((clip[j : j + 3 * RATE], (i + j // (3 * RATE)) % 5 == 0))
    log(f"  {len(speech)} sentences, {len(near)} similar words")

    def background(r: np.random.Generator, n: int, held: bool) -> np.ndarray:
        kind = r.random()
        if kind < 0.05:
            return np.zeros(n, np.float32)  # digital silence: a muted or noise-suppressed microphone
        if kind < 0.3:
            return noise(r, n) * 10 ** (r.uniform(-75, -55) / 20)  # a quiet room
        if kind < 0.65:
            return noise(r, n) * 10 ** (r.uniform(-60, -38) / 20)
        if kind < 0.8 and mine_room:
            clip = mine_room[r.integers(len(mine_room))]
            reps = int(np.ceil(n / max(1, len(clip)))) + 1
            x = np.tile(clip, reps)
            start = r.integers(max(1, len(x) - n))
            return x[start : start + n] * 10 ** (r.uniform(-6, 6) / 20)
        # Babble: other speech, far away.
        x = noise(r, n) * 10 ** (r.uniform(-70, -50) / 20)
        pool = [c for c, h in speech if h == held]
        for _ in range(1 + n // (3 * RATE)):
            clip = pool[r.integers(len(pool))]
            place(x, level(clip, r.uniform(-50, -34)), int(r.integers(0, n + len(clip))))
        return x

    def voiced(r: np.random.Generator, clip: np.ndarray) -> np.ndarray:
        x = speed(clip, r.uniform(0.92, 1.08)) if r.random() < 0.5 else clip
        if r.random() < 0.4:
            x = reverb(x, r)
        if r.random() < 0.15:
            x = band(x, r.uniform(150, 400), r.uniform(3000, 7000))
        return x

    def recording(r: np.random.Generator, seconds: float, held: bool, p_name: float):
        """A long recording: names (with talk before and after), sentences, similar words and
        quiet, over changing room noise. Returns the sound and where each name ends."""
        names = [c for c, h in positives if h == held]
        mine = [c for c, h in yours if h == held]
        talk = [c for c, h in speech if h == held]
        close = [c for c, h in near if h == held] or [c for c, _ in near]
        parts, marks, at = [], [], 0
        while at < seconds * RATE:
            seg = [np.zeros(int(r.uniform(0.2, 1.5) * RATE), np.float32)]
            kind = r.random()
            loud = r.uniform(-32, -6)
            if kind < p_name:
                pool = mine if mine and r.random() < 0.35 else names
                if r.random() < 0.3:
                    seg += [level(voiced(r, talk[r.integers(len(talk))]), loud + r.uniform(-6, 3)),
                            np.zeros(int(r.uniform(0.1, 0.5) * RATE), np.float32)]
                seg.append(level(voiced(r, pool[r.integers(len(pool))]), loud))
                marks.append(at + sum(len(x) for x in seg))
                if r.random() < 0.45:  # the request, right after the name
                    seg += [np.zeros(int(r.uniform(0.0, 0.25) * RATE), np.float32),
                            level(voiced(r, talk[r.integers(len(talk))]), loud + r.uniform(-6, 3))]
            elif kind < p_name + 0.4:
                seg.append(level(voiced(r, talk[r.integers(len(talk))]), loud))
            elif kind < p_name + 0.6:
                if r.random() < 0.4:
                    seg += [level(voiced(r, talk[r.integers(len(talk))]), loud),
                            np.zeros(int(r.uniform(0.1, 0.4) * RATE), np.float32)]
                seg.append(level(voiced(r, close[r.integers(len(close))]), loud))
            else:
                seg.append(np.zeros(int(r.uniform(1.0, 3.0) * RATE), np.float32))
            piece = np.concatenate(seg)
            piece = piece + background(r, len(piece), held)
            parts.append(piece.astype(np.float32))
            at += len(piece)
        return np.concatenate(parts), marks

    log(f"building {a.minutes:.0f} minutes of training recordings and their features ...")
    t = time.time()
    frames_list, pos_list, neg_list, offset = [], [], [], 0
    for _ in range(max(1, int(round(a.minutes / 15)))):
        audio, marks = recording(rng, a.minutes * 60 / max(1, int(round(a.minutes / 15))), False, 0.35)
        f = features.stream(audio)
        pos, neg = label(len(f), marks)
        frames_list.append(f)
        pos_list.append(pos + offset)
        neg_list.append(neg + offset)
        offset += len(f)
    frames = np.concatenate(frames_list).astype(np.float32)
    pos_idx = np.concatenate(pos_list)
    neg_idx = np.concatenate(neg_list)
    log(f"  {len(pos_idx)} windows of the name, {len(neg_idx)} without it, in {time.time() - t:.0f} s")

    if a.no_real:
        real_train = real_test = None
    else:
        real = np.load(base / "wake" / "validation_set_features.npy").astype(np.float32)
        cut = int(len(real) * 0.75)
        real_train, real_test = real[:cut], real[cut:]
        log(f"  real sound: {len(real_train) * STEP / 3600:.1f} h to learn from, {len(real_test) * STEP / 3600:.1f} h to measure")

    net = Net(FRAMES * 96, a.hidden, rng)
    sample_x = [gather(frames, rng.choice(pos_idx, 4000)), gather(frames, rng.choice(neg_idx, 8000))]
    if real_train is not None:
        sample_x.append(gather(real_train, rng.integers(FRAMES - 1, len(real_train), 8000)))
    sample_x = np.concatenate(sample_x)
    net.mean = sample_x.mean(axis=0).astype(np.float32)
    net.std = (sample_x.std(axis=0) + 1e-3).astype(np.float32)
    del sample_x

    hard = {"frames": None, "ends": None}

    def sample(step: int):
        parts = [gather(frames, rng.choice(pos_idx, 128)), gather(frames, rng.choice(neg_idx, 128))]
        labels = [np.ones(128), np.zeros(128)]
        if real_train is not None:
            parts.append(gather(real_train, rng.integers(FRAMES - 1, len(real_train), 128)))
            labels.append(np.zeros(128))
        if hard["frames"] is not None:
            hf, he = hard["frames"]
            for source, ends in zip(hf, he):
                if len(ends):
                    parts.append(gather(source, rng.choice(ends, 32)))
                    labels.append(np.zeros(32))
        return np.concatenate(parts), np.concatenate(labels).astype(np.float32)

    def mine(step: int):
        """The negatives it scores highest now, to see more of them."""
        sources, picks = [frames], []
        s = scores_of(net, frames, neg_idx)
        picks.append(neg_idx[np.argsort(s)[-3000:]])
        if real_train is not None:
            ends = rng.integers(FRAMES - 1, len(real_train), 150_000)
            s = scores_of(net, real_train, ends)
            sources.append(real_train)
            picks.append(ends[np.argsort(s)[-3000:]])
        hard["frames"] = (sources, picks)
        worst = [float(net.score(gather(src, p[-100:])).mean()) for src, p in zip(sources, picks)]
        log(f"  mined hard negatives (their top 100 score {', '.join(f'{w:.2f}' for w in worst)})")

    log("training ...")
    train(net, sample, a.steps, rng, mine=mine)

    log("measuring on recordings it has not heard ...")
    test_audio, test_marks = recording(rng, 12 * 60, True, 0.2)
    test_frames = features.stream(test_audio)
    test_scores = scores_of(net, test_frames, np.arange(FRAMES - 1, len(test_frames)))
    test_ends = step_ends(len(test_frames))[FRAMES - 1 :]
    marks = np.asarray(test_marks)
    synthetic_hours = (len(test_audio) / RATE - len(marks) * 1.1) / 3600
    if real_test is not None:
        real_scores = scores_of(net, real_test, np.arange(FRAMES - 1, len(real_test)))
        real_ends = np.arange(len(real_scores)) * CHUNK
        real_hours = len(real_test) * STEP / 3600
    table = []
    for consecutive in (1, 2, 3):
        for threshold in (0.5, 0.7, 0.8, 0.9, 0.95, 0.97, 0.98, 0.99, 0.995, 0.998, 0.999):
            wakes = detections(test_scores, test_ends, threshold, consecutive)
            near_mark = lambda w: np.any((w >= marks - 0.5 * RATE) & (w <= marks + 0.6 * RATE))
            hit = sum(np.any((wakes >= m - 0.5 * RATE) & (wakes <= m + 0.6 * RATE)) for m in marks)
            false = sum(not near_mark(w) for w in wakes)
            real_false = (
                len(detections(real_scores, real_ends, threshold, consecutive)) / real_hours
                if real_test is not None
                else float("nan")
            )
            table.append((consecutive, threshold, hit / len(marks), false / synthetic_hours, real_false))
    log("  steps  threshold  names heard  false wakes/h (synthetic)  false wakes/h (real sound)")
    for c, th, rec, fs, fr in table:
        log(f"  {c:5d}  {th:9.3f}  {rec:11.0%}  {fs:26.1f}  {fr:26.2f}")
    ok = [row for row in table if (np.isnan(row[4]) or row[4] <= 0.5) and row[3] <= 3.0]
    if not ok:
        ok = [min(table, key=lambda r: (r[4] if not np.isnan(r[4]) else r[3], -r[2]))]
    consecutive, threshold, recall, false_synth, false_real = max(ok, key=lambda r: (r[2], r[1], -r[0]))
    log(f"chosen: {consecutive} step(s) at {threshold}: {recall:.0%} of the names heard, "
        f"{false_real:.2f} false wakes per hour of real sound, {false_synth:.1f} on the synthetic test")

    model = {
        "format": 1,
        "name": name,
        "phrase": a.phrase,
        "threshold": threshold,
        "consecutive": consecutive,
        "frames": FRAMES,
        "features": dict(FEATURE_FILES),
        "license": "CC-BY-NC-SA-4.0 (trained with openWakeWord's features)" if not a.no_real else "synthetic data only",
        "trained": time.strftime("%Y-%m-%d"),
        "measured": {
            "names_heard": round(recall, 3),
            "false_wakes_per_hour_real": None if np.isnan(false_real) else round(false_real, 2),
            "false_wakes_per_hour_synthetic": round(false_synth, 2),
            "real_hours": None if real_test is None else round(real_hours, 1),
            "your_recordings": len(mine_wake),
        },
        "mean": b64(net.mean),
        "std": b64(net.std),
        "layers": [
            {"inputs": int(net.w1.shape[0]), "outputs": int(net.w1.shape[1]), "w": b64(net.w1), "b": b64(net.b1), "act": "relu"},
            {"inputs": int(net.w2.shape[0]), "outputs": 1, "w": b64(net.w2), "b": b64(net.b2), "act": "sigmoid"},
        ],
    }
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(model, indent=1), encoding="utf-8")
    log(f"wrote {out} in {(time.time() - started) / 60:.1f} min")


if __name__ == "__main__":
    main()
