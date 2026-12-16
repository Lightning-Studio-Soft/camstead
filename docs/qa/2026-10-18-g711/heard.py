#!/usr/bin/env python3
"""What an Android emulator played (ADR 0050 QA, device_qa.sh journey).

The emulator's own sound output (16 kHz mono, s16), recorded from the null
sink it plays into (or through its gRPC streamAudio, which thins out when
the machine is busy), cut by the `span <name> <from ms> <to ms> ...` results
of integration_test/g711_test.dart (the phone's wall clock). Per span, from
20 ms windows (Goertzel): the test pattern's 1 kHz beeps (how many, how far
apart), the 440 Hz bed between them, and the beeps' level against the bed's
(0.5 against 0.05 at the camera: a ratio of 10).

    heard.py <audio.json> <results.txt>
"""

import array
import base64
import json
import math
import sys

RATE = 16000
WINDOW = RATE // 50


def messages(path):
    """grpcurl prints each message as its own (pretty-printed) JSON object."""
    text = open(path, encoding="utf-8").read()
    decoder = json.JSONDecoder()
    i = 0
    while True:
        while i < len(text) and text[i].isspace():
            i += 1
        if i >= len(text):
            return
        obj, i = decoder.raw_decode(text, i)
        yield obj


def goertzel(x, hz):
    k = 2 * math.cos(2 * math.pi * hz / RATE)
    s1 = s2 = 0.0
    for v in x:
        s1, s2 = v + k * s1 - s2, s1
    return math.sqrt(max(s1 * s1 + s2 * s2 - k * s1 * s2, 0)) * 2 / len(x)


def recorded(path):
    """(PCM as floats, the epoch µs of its first sample).

    `<file>.raw`: s16le recorded in real time (parec on the emulator's
    sink), its start in `<file>.raw.start`; otherwise grpcurl's
    streamAudio messages, each placed by its own timestamp.
    """
    if path.endswith(".raw"):
        t0 = int(open(path + ".start", encoding="utf-8").read())
        data = open(path, "rb").read()
        pcm = array.array("f", (s / 32768 for s in array.array("h", data[: len(data) // 2 * 2])))
        print(f"emulator sound: {len(pcm) / RATE:.1f} s recorded from its sink")
        return pcm, t0
    packets = []
    for m in messages(path):
        data = base64.b64decode(m.get("audio", ""))
        if data:
            packets.append((int(m.get("timestamp", 0)), data))
    if not packets:
        return None, 0
    t0 = packets[0][0]
    end = max(ts + len(d) // 2 * 1_000_000 // RATE for ts, d in packets)
    pcm = array.array("f", bytes(4 * ((end - t0) * RATE // 1_000_000 + RATE)))
    for ts, data in packets:
        at = (ts - t0) * RATE // 1_000_000
        for j, s in enumerate(array.array("h", data)):
            pcm[at + j] = s / 32768
    heard = sum(len(d) // 2 for _, d in packets) / RATE
    print(f"emulator sound: {len(packets)} packets, {heard:.1f} s of sound over {(end - t0) / 1e6:.1f} s")
    return pcm, t0


def main():
    pcm, t0 = recorded(sys.argv[1])
    results = sys.argv[2]
    if not pcm:
        print("FAILED: no sound came from the emulator")
        return 1

    failures = 0
    for line in open(results, encoding="utf-8"):
        f = line.split()
        if len(f) < 4 or f[0] != "span":
            continue
        name, start, stop = f[1], int(f[2]), int(f[3])
        # Past the player's start, to the span's end.
        a = max(0, ((start + 700) * 1000 - t0) * RATE // 1_000_000)
        b = max(a, min(len(pcm), (stop * 1000 - t0) * RATE // 1_000_000))
        windows = [pcm[i : i + WINDOW] for i in range(a, b - WINDOW, WINDOW)]
        if not windows:
            print(f"{name}: FAILED: nothing recorded in this span")
            failures += 1
            continue
        k = [goertzel(w, 1000) for w in windows]
        bed = sorted(goertzel(w, 440) for w, x in zip(windows, k) if x < 0.1 * max(k))
        peak = max(k)
        bed_level = bed[len(bed) // 2] if bed else 0.0
        # A beep's windows; one beep even where the recording's packets
        # (placed by their own times) leave a dip inside it.
        starts, last = [], None
        for i, x in enumerate(k):
            t = i * WINDOW / RATE
            if x > 0.5 * peak and peak > 1e-4:
                if last is None or t - last > 0.3:
                    starts.append(t)
                last = t
        gaps = [round(y - x, 2) for x, y in zip(starts, starts[1:])]
        seconds = (b - a) / RATE
        ratio = peak / bed_level if bed_level else float("inf")
        # Live view's jitter buffer may stretch time a little.
        ok = (
            peak > 1e-3
            and len(starts) >= int(seconds // 2)
            and all(1.8 <= g <= 2.2 for g in gaps)
            and 5 < ratio < 20
        )
        failures += not ok
        print(
            f"{name}: {'ok' if ok else 'FAILED'}: {seconds:.1f} s, {len(starts)} beeps "
            f"{'every ' + str(min(gaps)) + '-' + str(max(gaps)) + ' s' if gaps else ''} "
            f"(at {', '.join(f'{s:.2f}' for s in starts)} s); "
            f"beep {peak:.4f}, bed {bed_level:.4f} (ratio {ratio:.1f})"
        )
    print(f"failures: {failures}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
