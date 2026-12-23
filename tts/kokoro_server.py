"""Kokoro-82M as a tiny local speech server for Wayfinder's spoken replies.

Wayfinder starts it (with the Python named in its settings, which needs kokoro-onnx) and stops
it with the model servers. It listens on 127.0.0.1 only.

    python kokoro_server.py --models <folder> [--port 8233] [--threads 2]

The folder holds kokoro-v1.0.onnx and voices-v1.0.bin (from the kokoro-onnx releases).

    GET  /health   200 once the model is loaded
    POST /speak    {"text": "...", "voice": "af_heart", "lang": "en-us", "speed": 1.0}
                   -> audio/wav, 16-bit mono

A voice named "edge:<name>" (edge:es-MX-DaliaNeural) is one of Microsoft's online neural voices,
through edge-tts when it is installed in this Python (pip install edge-tts): free and natural, but
the text goes to Microsoft. It comes back as audio/mpeg (MP3), which Wayfinder decodes.
"""

import argparse
import io
import json
import os
import sys
import time
import wave
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


def below_normal_priority():
    """Speech is short work: it should never slow down what the user is doing."""
    if os.name == "nt":
        import ctypes

        BELOW_NORMAL_PRIORITY_CLASS = 0x4000
        ctypes.windll.kernel32.SetPriorityClass(
            ctypes.windll.kernel32.GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS
        )


def load(models: Path, threads: int):
    import onnxruntime as ort
    from kokoro_onnx import Kokoro

    def on(providers):
        options = ort.SessionOptions()
        options.intra_op_num_threads = threads
        options.inter_op_num_threads = 1
        if "DmlExecutionProvider" in providers:
            # DirectML refuses memory patterns and parallel execution.
            options.enable_mem_pattern = False
            options.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
        session = ort.InferenceSession(str(models / "kokoro-v1.0.onnx"), options, providers=providers)
        kokoro = Kokoro.from_session(session, str(models / "voices-v1.0.bin"))
        # The first sentence is the slowest: it is made here, while nobody waits for it.
        kokoro.create("Ready.", voice="af_heart", speed=1.0, lang="en-us")
        return kokoro

    # The GPU when onnxruntime-directml is installed and can run the model, else the CPU.
    # (kokoro-v1.0.onnx stops at a ConvTranspose layer on DirectML as of onnxruntime 1.24.)
    if "DmlExecutionProvider" in ort.get_available_providers():
        try:
            return on(["DmlExecutionProvider", "CPUExecutionProvider"])
        except Exception as e:
            print(f"the GPU cannot run Kokoro ({type(e).__name__}); using the CPU", flush=True)
    return on(["CPUExecutionProvider"])


# The service answers in about a second, but now and then one request takes four or five. A second
# one, sent when the first is this late (in seconds), then most likely answers sooner.
ONLINE_LATE = 1.6


async def first_of_two(make, late: float):
    """What `make()` gives, or a second try of it when the first is late or fails: the first good
    answer. The other try is dropped."""
    import asyncio

    tries = [asyncio.ensure_future(make())]
    try:
        await asyncio.wait(tries, timeout=late)
        if not tries[0].done() or tries[0].exception():
            tries.append(asyncio.ensure_future(make()))
        waiting = set(tries)
        while waiting:
            done, waiting = await asyncio.wait(waiting, return_when=asyncio.FIRST_COMPLETED)
            good = [t for t in done if not t.exception()]
            if good:
                return good[0].result()
        return tries[-1].result()
    finally:
        for t in tries:
            t.cancel()
        await asyncio.gather(*tries, return_exceptions=True)


def online_voice(text: str, voice: str, speed: float) -> bytes:
    """Microsoft's online neural voice, as MP3."""
    try:
        import edge_tts
    except ImportError:
        raise RuntimeError(
            "the online voices need edge-tts in the Python that runs this server: "
            "pip install edge-tts"
        ) from None
    import asyncio

    rate = f"{round((speed - 1.0) * 100):+d}%"

    async def make() -> bytes:
        audio = bytearray()
        async for chunk in edge_tts.Communicate(text, voice, rate=rate).stream():
            if chunk["type"] == "audio":
                audio.extend(chunk["data"])
        return bytes(audio)

    return asyncio.run(first_of_two(make, ONLINE_LATE))


def to_wav(samples, rate: int) -> bytes:
    import numpy as np

    pcm = (np.clip(samples, -1.0, 1.0) * 32767).astype("<i2").tobytes()
    out = io.BytesIO()
    with wave.open(out, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(pcm)
    return out.getvalue()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--models", required=True, type=Path)
    parser.add_argument("--port", type=int, default=8233)
    parser.add_argument("--threads", type=int, default=2)
    args = parser.parse_args()

    below_normal_priority()
    started = time.time()
    kokoro = load(args.models, args.threads)
    try:
        # Loading it takes a moment too: here, not in the first reply an online voice says.
        import edge_tts  # noqa: F401
    except ImportError:
        pass
    voices = set(kokoro.get_voices())
    print(
        f"kokoro loaded in {time.time() - started:.1f} s, {len(voices)} voices",
        flush=True,
    )

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass  # what is said is not logged

        def reply(self, code: int, body: bytes, kind: str = "text/plain"):
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/health":
                self.reply(200, b"ok")
            else:
                self.reply(404, b"not found")

        def do_POST(self):
            if self.path != "/speak":
                return self.reply(404, b"not found")
            try:
                length = int(self.headers.get("Content-Length", "0"))
                ask = json.loads(self.rfile.read(min(length, 1 << 16)))
                text = str(ask.get("text", "")).strip()[:2000]
                voice = str(ask.get("voice", "af_heart"))
                if voice.startswith("edge:") and text:
                    speed = float(ask.get("speed", 1.0))
                    mp3 = online_voice(text, voice[len("edge:"):], speed)
                    return self.reply(200, mp3, "audio/mpeg")
                if voice not in voices:
                    return self.reply(400, f"no voice {voice!r}".encode())
                lang = str(ask.get("lang", "en-us"))
                speed = float(ask.get("speed", 1.0))
                if not text:
                    return self.reply(400, b"nothing to say")
                samples, rate = kokoro.create(text, voice=voice, speed=speed, lang=lang)
                self.reply(200, to_wav(samples, rate), "audio/wav")
            except Exception as e:  # noqa: BLE001 - the caller gets the reason
                print(f"could not speak: {type(e).__name__}: {e}", flush=True)
                self.reply(500, str(e).encode())

    server = HTTPServer(("127.0.0.1", args.port), Handler)
    print(f"listening on 127.0.0.1:{args.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
