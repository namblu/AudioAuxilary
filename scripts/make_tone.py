"""Generate a 5 second 440 Hz + 660 Hz stereo test tone with soft fades."""
import math, struct, sys, wave

path = sys.argv[1] if len(sys.argv) > 1 else "tone.wav"
rate = 48000
seconds = 5
fade = 0.08
frames = []
for i in range(rate * seconds):
    t = i / rate
    env = 1.0
    if t < fade:
        env = t / fade
    elif t > seconds - fade:
        env = max(0.0, (seconds - t) / fade)
    a = 0.28 * env * math.sin(2 * math.pi * 440 * t)
    b = 0.28 * env * math.sin(2 * math.pi * 660 * t)
    frames.append(struct.pack("<hh", int(a * 32767), int(b * 32767)))
with wave.open(path, "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(rate)
    w.writeframes(b"".join(frames))
print(path)
