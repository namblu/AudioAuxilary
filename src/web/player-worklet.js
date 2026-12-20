/**
 * Audio Auxilary jitter buffer + stereo player.
 *
 * Runs on the audio thread at 48 kHz. Incoming float frames are queued in a
 * fixed-size ring buffer. Playback starts once `prebufferFrames` have arrived;
 * if the queue runs dry the processor re-primes, which trades a tiny pause for
 * glitch-free playback. Excess latency is trimmed to `maxFrames`.
 */
class AuxPlayerProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    // Two seconds of stereo headroom at 48 kHz.
    this.capacity = 96000;
    this.left = new Float32Array(this.capacity);
    this.right = new Float32Array(this.capacity);
    this.readIndex = 0;
    this.writeIndex = 0;
    this.available = 0;

    this.prebufferFrames = 5760; // 120 ms
    this.maxFrames = 13440; // 280 ms
    this.primed = false;

    this.underruns = 0;
    this.drops = 0;
    this.reportCountdown = 0;

    this.port.onmessage = (event) => {
      const msg = event.data;
      if (msg.type === 'push') {
        this.push(msg.left, msg.right);
      } else if (msg.type === 'config') {
        if (Number.isFinite(msg.prebufferFrames)) {
          this.prebufferFrames = Math.max(480, Math.min(this.capacity / 4, Math.round(msg.prebufferFrames)));
        }
        if (Number.isFinite(msg.maxFrames)) {
          this.maxFrames = Math.max(this.prebufferFrames, Math.min(this.capacity - 480, Math.round(msg.maxFrames)));
        }
        this.trimToMax();
      } else if (msg.type === 'flush') {
        this.reset();
      }
    };
  }

  reset() {
    this.readIndex = 0;
    this.writeIndex = 0;
    this.available = 0;
    this.primed = false;
    this.underruns = 0;
    this.drops = 0;
    this.reportNow();
  }

  trimToMax() {
    if (this.available > this.maxFrames) {
      const drop = this.available - this.maxFrames;
      this.readIndex = (this.readIndex + drop) % this.capacity;
      this.available -= drop;
      this.drops += drop;
    }
  }

  push(left, right) {
    const incoming = Math.min(left.length, right.length);
    if (incoming <= 0) return;

    // If a single frame somehow exceeds the ring, keep only its newest part.
    let offset = 0;
    if (incoming > this.capacity) offset = incoming - this.capacity;
    const count = incoming - offset;

    // Make room by discarding the oldest audio (keeps latency bounded).
    const free = this.capacity - this.available;
    if (count > free) {
      const drop = count - free;
      this.readIndex = (this.readIndex + drop) % this.capacity;
      this.available -= drop;
      this.drops += drop;
    }

    const first = Math.min(count, this.capacity - this.writeIndex);
    this.left.set(left.subarray(offset, offset + first), this.writeIndex);
    this.right.set(right.subarray(offset, offset + first), this.writeIndex);
    const second = count - first;
    if (second > 0) {
      this.left.set(left.subarray(offset + first, offset + count), 0);
      this.right.set(right.subarray(offset + first, offset + count), 0);
    }
    this.writeIndex = (this.writeIndex + count) % this.capacity;
    this.available += count;

    // Keep latency near the configured ceiling instead of letting it drift.
    if (this.available > this.maxFrames + this.prebufferFrames) {
      const drop = this.available - this.maxFrames;
      this.readIndex = (this.readIndex + drop) % this.capacity;
      this.available -= drop;
      this.drops += drop;
      if (this.available < this.prebufferFrames) this.primed = false;
    }
  }

  process(_inputs, outputs) {
    const output = outputs[0];
    if (!output || output.length === 0) return true;
    const leftOut = output[0];
    const rightOut = output[1] || output[0];
    const frames = leftOut.length;

    // If the queue ran empty between quanta, re-prime at the next packet.
    if (this.primed && this.available === 0) {
      this.primed = false;
      this.underruns++;
    }

    if (!this.primed) {
      if (this.available >= this.prebufferFrames) {
        this.primed = true;
      } else {
        leftOut.fill(0);
        if (output[1]) rightOut.fill(0);
        this.report(frames);
        return true;
      }
    }

    let i = 0;
    const writable = Math.min(frames, this.available);
    while (i < writable) {
      leftOut[i] = this.left[this.readIndex];
      if (output[1]) rightOut[i] = this.right[this.readIndex];
      this.readIndex = (this.readIndex + 1) % this.capacity;
      i++;
    }
    this.available -= writable;

    if (i < frames) {
      // Ran dry in the middle of a render quantum.
      for (let j = i; j < frames; j++) {
        leftOut[j] = 0;
        if (output[1]) rightOut[j] = 0;
      }
      this.primed = false;
      this.underruns++;
    }

    this.report(frames);
    return true;
  }

  report(frames) {
    this.reportCountdown -= frames;
    if (this.reportCountdown <= 0) {
      this.reportCountdown = 12000; // report about every 250 ms
      this.reportNow();
    }
  }

  reportNow() {
    this.port.postMessage({
      type: 'stats',
      bufferedFrames: this.available,
      bufferedMs: Math.round((this.available / 48000) * 1000),
      prebufferMs: Math.round((this.prebufferFrames / 48000) * 1000),
      primed: this.primed,
      underruns: this.underruns,
      drops: this.drops,
    });
  }
}

registerProcessor('aux-player', AuxPlayerProcessor);
