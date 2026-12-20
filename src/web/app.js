/* Audio Auxilary — receiver client
 * Vanilla JS, no build step. Opus via WebCodecs when available, with an
 * automatic raw-PCM fallback so every modern browser can listen.
 */
(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);

  const LATENCY = {
    low: { prebufferMs: 60, maxMs: 150 },
    balanced: { prebufferMs: 120, maxMs: 300 },
    smooth: { prebufferMs: 220, maxMs: 560 },
  };

  const ICONS = {
    play: '<svg viewBox="0 0 24 24"><path d="M8 5.6v12.8c0 .82.9 1.32 1.6.92l10.1-6.4a1.08 1.08 0 0 0 0-1.84L9.6 4.68A1.08 1.08 0 0 0 8 5.6z" fill="currentColor"/></svg>',
    stop: '<svg viewBox="0 0 24 24"><rect x="6.5" y="6.5" width="11" height="11" rx="3.2" fill="currentColor"/></svg>',
    spinner: '<svg viewBox="0 0 24 24" fill="none"><circle cx="12" cy="12" r="8.4" stroke="currentColor" stroke-opacity=".24" stroke-width="2.4"/><path d="M12 3.6a8.4 8.4 0 0 1 8.4 8.4" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"/></svg>',
  };

  const store = {
    get(key, fallback) {
      try {
        const value = localStorage.getItem(key);
        return value === null ? fallback : value;
      } catch (_) {
        return fallback;
      }
    },
    set(key, value) {
      try {
        localStorage.setItem(key, String(value));
      } catch (_) {
        /* private mode */
      }
    },
  };

  const savedVolume = parseFloat(store.get('aa_volume', '0.8'));
  const savedLatency = store.get('aa_latency', 'balanced');

  const state = {
    session: false,
    info: null,
    ws: null,
    connSeq: 0,
    wsState: 'idle', // idle | connecting | open | reconnecting
    reconnectTimer: null,
    reconnectAttempts: 0,
    format: 'opus',
    pcmFallback: store.get('aa_pcm', '0') === '1',
    streamActive: false,
    stream: null,
    decoder: null,
    streamEpoch: 0,
    nextDecodeTimestamp: 0,
    latency: LATENCY[savedLatency] ? savedLatency : 'balanced',
    volume: Number.isFinite(savedVolume) ? Math.min(1, Math.max(0, savedVolume)) : 0.8,
    muted: store.get('aa_muted', '0') === '1',
    player: null,
    playerStats: { bufferedMs: 0, prebufferMs: 120, primed: false, underruns: 0, drops: 0 },
    stats: { packets: 0, bytes: 0, windowBytes: 0, kbps: 0, decodedFrames: 0 },
    fallbackScheduled: false,
    toastTimer: null,
    lastHealthKey: '',
  };

  /* ------------------------------------------------------------------ */
  /* Small UI helpers                                                    */
  /* ------------------------------------------------------------------ */

  function showToast(message, isError = false) {
    const toast = $('toast');
    if (!toast) return;
    toast.textContent = message;
    toast.classList.toggle('error', !!isError);
    toast.classList.add('show');
    clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => toast.classList.remove('show'), 3600);
  }

  function setPill(kind, text) {
    $('statusPill').dataset.state = kind;
    $('statusText').textContent = text;
  }

  function setEyebrow(live, text) {
    const badge = $('sourceBadge');
    badge.dataset.live = live ? 'true' : 'false';
    $('sourceBadgeText').textContent = text;
  }

  function setHealth(kind, value, meta) {
    const key = `${kind}|${value}|${meta}`;
    if (state.lastHealthKey === key) return;
    state.lastHealthKey = key;
    $('healthCard').dataset.health = kind;
    $('statHealth').textContent = value;
    $('statHealthMeta').textContent = meta;
  }

  function setButton(mode, label, iconKind) {
    const btn = $('listenBtn');
    const icon = $('listenIcon');
    btn.dataset.mode = mode;
    $('listenLabel').textContent = label;
    icon.classList.toggle('spin', iconKind === 'spinner');
    icon.innerHTML = ICONS[iconKind] || ICONS.play;
  }

  function setHero(view, visualText, top, bottom, subtitle, buttonLabel, iconKind) {
    $('hero').dataset.state = view;
    $('visualCenter').dataset.state = view;
    $('visualState').textContent = visualText;
    $('heroTitleTop').textContent = top;
    $('heroTitleBottom').textContent = bottom;
    $('heroSubtitle').textContent = subtitle;
    let mode = 'start';
    if (iconKind === 'spinner') mode = 'connecting';
    else if (iconKind === 'stop') mode = view === 'waiting' ? 'waiting' : 'stop';
    setButton(mode, buttonLabel, iconKind);
  }

  function updateVersion(version) {
    if (version) $('versionTag').textContent = `v${version}`;
  }

  /* ------------------------------------------------------------------ */
  /* Stats panels                                                        */
  /* ------------------------------------------------------------------ */

  function resetPlayerStats() {
    state.playerStats = {
      bufferedMs: 0,
      prebufferMs: LATENCY[state.latency].prebufferMs,
      primed: false,
      underruns: 0,
      drops: 0,
    };
  }

  function resetStreamCounters() {
    state.stats = { packets: 0, bytes: 0, windowBytes: 0, kbps: 0, decodedFrames: 0 };
    resetPlayerStats();
  }

  function setStatsPlaceholder(kind, info) {
    const stream = info && info.active ? info.stream : null;
    let codec = 'Opus';
    let codecMeta = '48 kHz · stereo';
    let bitrate = '—';
    let bitrateMeta = 'waiting for audio';
    let health = ['idle', 'Idle', 'no stream playing'];

    if (kind === 'available' && stream) {
      bitrate = `${stream.bitrate_kbps} kbps`;
      bitrateMeta = 'ready when you are';
      health = ['idle', 'Idle', 'tap start to connect'];
    } else if (kind === 'connecting') {
      bitrateMeta = 'negotiating stream';
      health = ['idle', 'Idle', 'connecting…'];
    } else if (kind === 'waiting') {
      bitrateMeta = 'waiting for your PC';
      health = ['idle', 'Standby', 'connected · no stream yet'];
    } else if (kind === 'reconnecting') {
      bitrateMeta = 'link dropped';
      health = ['warn', 'Retrying', 'restoring connection'];
    }

    $('statCodec').textContent = codec;
    $('statCodecMeta').textContent = codecMeta;
    $('statBitrate').textContent = bitrate;
    $('statBitrateMeta').textContent = bitrateMeta;
    $('statBuffer').textContent = '— ms';
    $('statBufferMeta').textContent = 'jitter buffer';
    setHealth(health[0], health[1], health[2]);
  }

  function updateLiveStatsUi() {
    if (!state.session || !state.streamActive || !state.stream) return;
    const stream = state.stream;
    const isPcm = state.format === 'pcm';
    const rate = Number(stream.sample_rate) || 48000;
    const khz = rate % 1000 === 0 ? String(rate / 1000) : (rate / 1000).toFixed(1);

    $('statCodec').textContent = isPcm ? 'PCM' : 'Opus';
    $('statCodecMeta').textContent = `${khz} kHz · ${stream.channels === 1 ? 'mono' : 'stereo'}${isPcm ? ' · compatible' : ''}`;

    const measured = Math.round(state.stats.kbps || 0);
    $('statBitrate').textContent = measured > 0 ? `${measured} kbps` : `${stream.bitrate_kbps} kbps`;
    $('statBitrateMeta').textContent = isPcm
      ? `raw audio · Opus target ${stream.bitrate_kbps} kbps`
      : `Opus target ${stream.bitrate_kbps} kbps`;

    const ps = state.playerStats;
    const target = LATENCY[state.latency].prebufferMs;
    $('statBuffer').textContent = `${Math.round(ps.bufferedMs || 0)} ms`;
    $('statBufferMeta').textContent = `${ps.primed ? 'playing' : 'buffering'} · target ${target} ms`;
  }

  function updateHealthUi() {
    if (!state.session || !state.streamActive) return;
    const ps = state.playerStats;
    const underruns = ps.underruns || 0;
    const droppedMs = Math.round((ps.drops || 0) / 48);
    if (underruns === 0 && droppedMs === 0) {
      setHealth('good', 'Excellent', 'no dropouts');
    } else if (underruns === 0) {
      setHealth('good', 'Stable', `${droppedMs} ms latency trimmed`);
    } else if (underruns <= 2 && droppedMs === 0) {
      setHealth('warn', 'Good', `${underruns} buffer refill${underruns === 1 ? '' : 's'}`);
    } else {
      setHealth(underruns > 4 ? 'bad' : 'warn', underruns > 4 ? 'Unstable' : 'Fair', `${underruns} underrun${underruns === 1 ? '' : 's'} · ${droppedMs} ms trimmed`);
    }
  }

  /* ------------------------------------------------------------------ */
  /* Idle / session rendering                                            */
  /* ------------------------------------------------------------------ */

  function renderIdleFromInfo() {
    if (state.session) return;
    const info = state.info;
    $('volumeRow').dataset.disabled = 'true';
    updateMediaUi(false);

    if (!info) {
      setPill('error', 'PC unreachable');
      setEyebrow(false, 'No connection to your PC');
      setHero(
        'error',
        'Offline',
        "Can't reach your PC,",
        'check the app.',
        'Make sure Audio Auxilary is running on your PC and that this device is on the same Wi-Fi.',
        'Start listening',
        'play'
      );
      setStatsPlaceholder('idle', null);
      return;
    }

    updateVersion(info.version);
    if (info.active && info.stream) {
      const s = info.stream;
      setPill('available', 'Stream live on PC');
      setEyebrow(true, `${s.source_label} · ready to play`);
      setHero(
        'available',
        'Tap to listen',
        "Your PC's sound,",
        'right here.',
        `${s.device_name} is streaming ${s.source_label.toLowerCase()} at ${s.bitrate_kbps} kbps. Tap start listening to tune in.`,
        'Start listening',
        'play'
      );
      setStatsPlaceholder('available', info);
    } else {
      setPill('idle', 'Looking for your PC…');
      setEyebrow(false, 'Searching for a stream');
      setHero(
        'idle',
        'Tap to listen',
        "Your PC's sound,",
        'right here.',
        'Audio Auxilary is ready. Start streaming on your PC, then tap start listening — audio begins automatically as soon as it is live.',
        'Start listening',
        'play'
      );
      setStatsPlaceholder('idle', null);
    }
  }

  function renderSessionUi() {
    if (!state.session) {
      renderIdleFromInfo();
      return;
    }
    const view = state.wsState === 'open' ? (state.streamActive ? 'live' : 'waiting') : state.wsState === 'reconnecting' ? 'reconnecting' : 'connecting';
    const volumeRow = $('volumeRow');
    updateMediaUi(state.wsState === 'open');

    if (view === 'live' && state.stream) {
      const s = state.stream;
      setPill('live', `Live · ${state.format === 'pcm' ? 'PCM' : 'Opus'}`);
      setEyebrow(true, `Live · ${s.source_label}`);
      setHero(
        'live',
        'Now playing',
        'Live from',
        'your PC.',
        `${s.source_label} · ${s.device_name} · ${s.bitrate_kbps} kbps`,
        'Stop listening',
        'stop'
      );
      volumeRow.dataset.disabled = 'false';
      updateLiveStatsUi();
      updateHealthUi();
    } else if (view === 'waiting') {
      setPill('waiting', 'Waiting for stream');
      setEyebrow(false, 'Connected · waiting for audio');
      setHero(
        'waiting',
        'Waiting for audio',
        'Listening for',
        'your PC…',
        'You are connected. Press “Start streaming” in the Audio Auxilary desktop app and sound will appear here automatically.',
        'Stop listening',
        'stop'
      );
      volumeRow.dataset.disabled = 'true';
      setStatsPlaceholder('waiting', null);
    } else if (view === 'reconnecting') {
      setPill('connecting', 'Reconnecting…');
      setEyebrow(false, 'Connection lost · retrying');
      setHero(
        'connecting',
        'Reconnecting',
        'Reconnecting',
        'to your PC…',
        'The link dropped. Retrying over your local network — keep this page open and audio will resume by itself.',
        'Cancel',
        'spinner'
      );
      volumeRow.dataset.disabled = 'true';
      setStatsPlaceholder('reconnecting', null);
    } else {
      setPill('connecting', 'Connecting…');
      setEyebrow(false, 'Opening a direct audio link');
      setHero(
        'connecting',
        'Connecting',
        'Reaching',
        'your PC…',
        'Setting up a direct, low-latency audio link over your local network.',
        'Cancel',
        'spinner'
      );
      volumeRow.dataset.disabled = 'true';
      setStatsPlaceholder('connecting', null);
    }
  }

  /* ------------------------------------------------------------------ */
  /* Audio playback (AudioWorklet + gain)                                */
  /* ------------------------------------------------------------------ */

  class AudioPlayer {
    constructor() {
      this.ctx = null;
      this.node = null;
      this.analyser = null;
      this.gain = null;
      this.freq = null;
      this.ready = false;
      this.initPromise = null;
      this.mode = 'worklet';
      this.script = null;
    }

    init() {
      if (this.ready) return Promise.resolve();
      if (!this.initPromise) {
        this.initPromise = this._init().catch((err) => {
          this.initPromise = null;
          throw err;
        });
      }
      return this.initPromise;
    }

    async _init() {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) throw new Error('This browser does not support the Web Audio API');
      try {
        // Force 48 kHz so the worklet consumes audio at its native rate; the
        // browser handles resampling to the device's actual output rate.
        this.ctx = new AC({ sampleRate: 48000, latencyHint: 'interactive' });
      } catch (_) {
        this.ctx = new AC({ latencyHint: 'interactive' });
      }
      // Kick off resume synchronously while we are still inside the tap.
      this.ctx.resume().catch(() => {});

      this.analyser = this.ctx.createAnalyser();
      this.analyser.fftSize = 512;
      this.analyser.smoothingTimeConstant = 0.72;
      this.gain = this.ctx.createGain();
      this.freq = new Uint8Array(this.analyser.frequencyBinCount);

      // AudioWorklet is only exposed in secure contexts (HTTPS or localhost).
      // Phones normally open the receiver over plain http://<lan-ip>, so fall
      // back to a ScriptProcessor ring buffer there. It is deprecated but works
      // in every browser and keeps LAN playback functional without TLS.
      let workletReady = false;
      if (this.ctx.audioWorklet && typeof AudioWorkletNode !== 'undefined') {
        try {
          await this.ctx.audioWorklet.addModule('/player-worklet.js');
          this.node = new AudioWorkletNode(this.ctx, 'aux-player', {
            numberOfInputs: 0,
            numberOfOutputs: 1,
            outputChannelCount: [2],
          });
          this.node.port.onmessage = (event) => {
            const msg = event.data;
            if (msg && msg.type === 'stats') {
              state.playerStats = {
                bufferedMs: msg.bufferedMs || 0,
                prebufferMs: msg.prebufferMs || LATENCY[state.latency].prebufferMs,
                primed: !!msg.primed,
                underruns: msg.underruns || 0,
                drops: msg.drops || 0,
              };
              if (state.session && state.streamActive) {
                updateLiveStatsUi();
                updateHealthUi();
              }
            }
          };
          this.mode = 'worklet';
          workletReady = true;
        } catch (_) {
          workletReady = false;
        }
      }

      if (!workletReady) {
        this._initScriptPlayer();
      }

      this.node.connect(this.analyser);
      this.analyser.connect(this.gain);
      this.gain.connect(this.ctx.destination);

      document.documentElement.dataset.player = this.mode;
      this.applyVolume(true);
      this.setLatency(state.latency);
      this.ready = true;
    }

    _initScriptPlayer() {
      this.mode = 'script';
      this.script = {
        capacity: 96000,
        left: new Float32Array(96000),
        right: new Float32Array(96000),
        readIndex: 0,
        writeIndex: 0,
        available: 0,
        prebufferFrames: 5760,
        maxFrames: 13440,
        primed: false,
        underruns: 0,
        drops: 0,
        reportCountdown: 0,
      };
      const node = this.ctx.createScriptProcessor(4096, 0, 2);
      node.onaudioprocess = (event) => this._scriptProcess(event);
      this.node = node;
    }

    _scriptReport(force) {
      const s = this.script;
      s.reportCountdown -= 4096;
      if (!force && s.reportCountdown > 0) return;
      s.reportCountdown = 12000;
      state.playerStats = {
        bufferedMs: Math.round((s.available / 48000) * 1000),
        prebufferMs: Math.round((s.prebufferFrames / 48000) * 1000),
        primed: s.primed,
        underruns: s.underruns,
        drops: s.drops,
      };
      if (state.session && state.streamActive) {
        updateLiveStatsUi();
        updateHealthUi();
      }
    }

    _scriptTrim() {
      const s = this.script;
      if (s.available > s.maxFrames) {
        const drop = s.available - s.maxFrames;
        s.readIndex = (s.readIndex + drop) % s.capacity;
        s.available -= drop;
        s.drops += drop;
      }
    }

    _scriptPush(left, right) {
      const s = this.script;
      const incoming = Math.min(left.length, right.length);
      if (incoming <= 0) return;
      let offset = 0;
      if (incoming > s.capacity) offset = incoming - s.capacity;
      const count = incoming - offset;

      const free = s.capacity - s.available;
      if (count > free) {
        const drop = count - free;
        s.readIndex = (s.readIndex + drop) % s.capacity;
        s.available -= drop;
        s.drops += drop;
      }

      const first = Math.min(count, s.capacity - s.writeIndex);
      s.left.set(left.subarray(offset, offset + first), s.writeIndex);
      s.right.set(right.subarray(offset, offset + first), s.writeIndex);
      const second = count - first;
      if (second > 0) {
        s.left.set(left.subarray(offset + first, offset + count), 0);
        s.right.set(right.subarray(offset + first, offset + count), 0);
      }
      s.writeIndex = (s.writeIndex + count) % s.capacity;
      s.available += count;

      if (s.available > s.maxFrames + s.prebufferFrames) {
        const drop = s.available - s.maxFrames;
        s.readIndex = (s.readIndex + drop) % s.capacity;
        s.available -= drop;
        s.drops += drop;
        if (s.available < s.prebufferFrames) s.primed = false;
      }
    }

    _scriptProcess(event) {
      const s = this.script;
      const out = event.outputBuffer;
      const leftOut = out.getChannelData(0);
      const rightOut = out.numberOfChannels > 1 ? out.getChannelData(1) : leftOut;
      const frames = leftOut.length;

      if (s.primed && s.available === 0) {
        s.primed = false;
        s.underruns++;
      }

      if (!s.primed) {
        if (s.available >= s.prebufferFrames) {
          s.primed = true;
        } else {
          leftOut.fill(0);
          if (rightOut !== leftOut) rightOut.fill(0);
          this._scriptReport(false);
          return;
        }
      }

      let i = 0;
      const writable = Math.min(frames, s.available);
      while (i < writable) {
        leftOut[i] = s.left[s.readIndex];
        if (rightOut !== leftOut) rightOut[i] = s.right[s.readIndex];
        s.readIndex = (s.readIndex + 1) % s.capacity;
        i++;
      }
      s.available -= writable;

      if (i < frames) {
        for (let j = i; j < frames; j++) {
          leftOut[j] = 0;
          if (rightOut !== leftOut) rightOut[j] = 0;
        }
        s.primed = false;
        s.underruns++;
      }

      this._scriptReport(false);
    }

    async resume() {
      if (!this.ctx) return;
      if (this.ctx.state !== 'running') {
        try {
          await this.ctx.resume();
        } catch (_) {
          /* needs another gesture */
        }
      }
    }

    setLatency(mode) {
      const preset = LATENCY[mode] || LATENCY.balanced;
      if (this.mode === 'worklet' && this.node) {
        this.node.port.postMessage({
          type: 'config',
          prebufferFrames: Math.round(preset.prebufferMs * 48),
          maxFrames: Math.round(preset.maxMs * 48),
        });
      } else if (this.script) {
        this.script.prebufferFrames = Math.round(preset.prebufferMs * 48);
        this.script.maxFrames = Math.round(preset.maxMs * 48);
        this._scriptTrim();
      }
    }

    applyVolume(immediate) {
      if (!this.gain || !this.ctx) return;
      const value = state.muted ? 0 : state.volume;
      const param = this.gain.gain;
      const now = this.ctx.currentTime;
      param.cancelScheduledValues(now);
      if (immediate) param.setValueAtTime(value, now);
      else param.setTargetAtTime(value, now, 0.015);
    }

    flush() {
      if (this.mode === 'worklet' && this.node) {
        this.node.port.postMessage({ type: 'flush' });
      } else if (this.script) {
        const s = this.script;
        s.readIndex = 0;
        s.writeIndex = 0;
        s.available = 0;
        s.primed = false;
        s.underruns = 0;
        s.drops = 0;
        this._scriptReport(true);
      }
    }

    push(left, right) {
      if (this.mode === 'worklet' && this.node) {
        this.node.port.postMessage({ type: 'push', left, right }, [left.buffer, right.buffer]);
      } else if (this.script) {
        this._scriptPush(left, right);
      }
    }

    spectrum() {
      if (!this.analyser || !this.freq) return null;
      this.analyser.getByteFrequencyData(this.freq);
      return this.freq;
    }
  }

  /* ------------------------------------------------------------------ */
  /* Opus (WebCodecs) + PCM decoding                                     */
  /* ------------------------------------------------------------------ */

  async function chooseFormat() {
    if (state.pcmFallback) return 'pcm';
    if (typeof window.AudioDecoder === 'undefined') return 'pcm';
    try {
      const support = await window.AudioDecoder.isConfigSupported({
        codec: 'opus',
        sampleRate: 48000,
        numberOfChannels: 2,
      });
      return support && support.supported ? 'opus' : 'pcm';
    } catch (_) {
      return 'pcm';
    }
  }

  function stopDecoder() {
    state.streamEpoch += 1;
    const decoder = state.decoder;
    state.decoder = null;
    if (decoder) {
      try {
        if (decoder.state !== 'closed') decoder.close();
      } catch (_) {
        /* already closed */
      }
    }
  }

  function schedulePcmFallback() {
    if (state.format === 'pcm' || state.fallbackScheduled) return;
    state.fallbackScheduled = true;
    state.pcmFallback = true;
    store.set('aa_pcm', '1');
    setTimeout(() => {
      state.fallbackScheduled = false;
      if (!state.session) return;
      showToast('Switched to compatible PCM audio for this device.');
      connectSocket();
    }, 0);
  }

  function startDecoder(stream) {
    stopDecoder();
    if (state.format !== 'opus') return;
    if (typeof window.AudioDecoder === 'undefined') {
      schedulePcmFallback();
      return;
    }
    const epoch = state.streamEpoch;
    try {
      const decoder = new window.AudioDecoder({
        output: (audioData) => onDecoded(audioData, epoch),
        error: (err) => {
          console.warn('Opus decoder error', err);
          if (state.decoder === decoder) schedulePcmFallback();
        },
      });
      decoder.configure({
        codec: 'opus',
        sampleRate: Number(stream.sampleRate) || 48000,
        numberOfChannels: Number(stream.channels) || 2,
      });
      state.decoder = decoder;
      state.nextDecodeTimestamp = 0;
    } catch (err) {
      console.warn('Opus decoder unavailable', err);
      schedulePcmFallback();
    }
  }

  function onDecoded(audioData, epoch) {
    try {
      if (epoch !== state.streamEpoch || !state.session || !state.streamActive || !state.player) return;
      const frames = audioData.numberOfFrames;
      const channels = audioData.numberOfChannels;
      if (!frames) return;
      const left = new Float32Array(frames);
      audioData.copyTo(left, { planeIndex: 0, format: 'f32-planar' });
      let right;
      if (channels > 1) {
        right = new Float32Array(frames);
        audioData.copyTo(right, { planeIndex: 1, format: 'f32-planar' });
      } else {
        right = left.slice();
      }
      state.player.push(left, right);
      state.stats.decodedFrames += frames;
    } catch (err) {
      console.warn('Opus output conversion failed', err);
      if (epoch === state.streamEpoch) schedulePcmFallback();
    } finally {
      try {
        audioData.close();
      } catch (_) {
        /* noop */
      }
    }
  }

  function handleBinary(buffer) {
    if (!buffer || buffer.byteLength === 0) return;
    if (!state.streamActive || !state.player) return;

    state.stats.packets += 1;
    state.stats.bytes += buffer.byteLength;
    state.stats.windowBytes += buffer.byteLength;

    if (state.format === 'pcm') {
      const view = new DataView(buffer);
      const samples = Math.floor(buffer.byteLength / 2);
      const frames = samples >> 1;
      if (!frames) return;
      const left = new Float32Array(frames);
      const right = new Float32Array(frames);
      for (let i = 0, offset = 0; i < frames; i++, offset += 4) {
        left[i] = view.getInt16(offset, true) / 32768;
        right[i] = view.getInt16(offset + 2, true) / 32768;
      }
      state.player.push(left, right);
      return;
    }

    const decoder = state.decoder;
    if (!decoder || decoder.state !== 'configured') return;
    const frameMs = (state.stream && Number(state.stream.frame_ms)) || 20;
    const timestamp = state.nextDecodeTimestamp;
    state.nextDecodeTimestamp += frameMs * 1000;
    try {
      const chunk = new EncodedAudioChunk({
        type: 'key',
        timestamp,
        duration: frameMs * 1000,
        data: new Uint8Array(buffer),
      });
      decoder.decode(chunk);
    } catch (err) {
      console.warn('Opus decode enqueue failed', err);
      schedulePcmFallback();
    }
  }

  /* ------------------------------------------------------------------ */
  /* Stream lifecycle                                                    */
  /* ------------------------------------------------------------------ */

  function activateStream(stream) {
    state.stream = stream;
    state.streamActive = true;
    state.wsState = 'open';
    resetStreamCounters();
    if (state.player) {
      state.player.flush();
      state.player.resume();
    }
    startDecoder(stream);
    renderSessionUi();
  }

  function deactivateStream() {
    state.streamActive = false;
    state.stream = null;
    stopDecoder();
    if (state.player) state.player.flush();
    resetStreamCounters();
  }

  function handleJson(raw) {
    let msg;
    try {
      msg = JSON.parse(raw);
    } catch (_) {
      return;
    }
    if (!msg || typeof msg !== 'object') return;

    if (msg.type === 'hello') {
      updateVersion(msg.version);
      if (msg.format) state.format = msg.format === 'pcm' ? 'pcm' : 'opus';
      state.wsState = 'open';
      if (msg.active && msg.stream) {
        activateStream(msg.stream);
      } else {
        deactivateStream();
        renderSessionUi();
      }
      return;
    }

    if (msg.type === 'stream_started' && msg.stream) {
      activateStream(msg.stream);
      return;
    }

    if (msg.type === 'stream_stopped') {
      const wasActive = state.streamActive;
      deactivateStream();
      if (state.session) renderSessionUi();
      if (wasActive) {
        const reason = msg.reason && msg.reason !== 'Stopped' ? msg.reason : '';
        showToast(reason ? `Stream ended — ${reason}` : 'Stream ended — waiting for your PC.');
      }
    }
  }

  function scheduleReconnect() {
    if (!state.session) return;
    clearTimeout(state.reconnectTimer);
    const delay = Math.min(4000, 600 * Math.pow(1.6, state.reconnectAttempts));
    state.reconnectAttempts += 1;
    state.reconnectTimer = setTimeout(() => {
      if (state.session) connectSocket();
    }, delay + Math.random() * 180);
  }

  async function connectSocket() {
    if (!state.session) return;
    clearTimeout(state.reconnectTimer);
    const seq = ++state.connSeq;

    // Tear down any previous socket quietly.
    if (state.ws) {
      const old = state.ws;
      state.ws = null;
      old.onopen = old.onmessage = old.onerror = old.onclose = null;
      try {
        old.close();
      } catch (_) {
        /* noop */
      }
    }
    deactivateStream();

    const format = await chooseFormat();
    if (seq !== state.connSeq || !state.session) return;
    state.format = format;

    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    let ws;
    try {
      ws = new WebSocket(`${proto}//${location.host}/ws?format=${format}`);
    } catch (_) {
      state.wsState = 'reconnecting';
      renderSessionUi();
      scheduleReconnect();
      return;
    }
    ws.binaryType = 'arraybuffer';
    state.ws = ws;

    const connectTimeout = setTimeout(() => {
      if (seq === state.connSeq && ws.readyState === WebSocket.CONNECTING) {
        try {
          ws.close();
        } catch (_) {
          /* noop */
        }
      }
    }, 5000);

    ws.onopen = () => {
      clearTimeout(connectTimeout);
      if (seq !== state.connSeq) return;
      state.reconnectAttempts = 0;
      // Wait for the server's `hello` before switching the UI.
    };

    ws.onmessage = (event) => {
      if (seq !== state.connSeq) return;
      if (typeof event.data === 'string') handleJson(event.data);
      else handleBinary(event.data);
    };

    ws.onerror = () => {
      /* onclose always follows */
    };

    ws.onclose = () => {
      clearTimeout(connectTimeout);
      if (seq !== state.connSeq) return;
      state.ws = null;
      deactivateStream();
      if (!state.session) return;
      state.wsState = 'reconnecting';
      renderSessionUi();
      scheduleReconnect();
    };
  }

  async function beginSession() {
    if (state.session) return;
    state.session = true;
    state.reconnectAttempts = 0;
    state.wsState = 'connecting';
    clearTimeout(state.reconnectTimer);

    if (!state.player) state.player = new AudioPlayer();
    renderSessionUi();

    try {
      await state.player.init();
      await state.player.resume();
    } catch (err) {
      state.session = false;
      state.wsState = 'idle';
      console.warn('Audio init failed', err);
      showToast(`Could not start audio: ${err && err.message ? err.message : 'unsupported browser'}`, true);
      state.player = null;
      await refreshInfo();
      renderIdleFromInfo();
      return;
    }

    if (!state.session) return;
    if (state.player.ctx && state.player.ctx.state !== 'running') {
      // Try once more; a tap anywhere on the page will also unblock it.
      state.player.resume();
    }
    connectSocket();
  }

  function endSession() {
    state.session = false;
    state.connSeq += 1;
    clearTimeout(state.reconnectTimer);
    if (state.ws) {
      const ws = state.ws;
      state.ws = null;
      ws.onopen = ws.onmessage = ws.onerror = ws.onclose = null;
      try {
        ws.close();
      } catch (_) {
        /* noop */
      }
    }
    state.wsState = 'idle';
    deactivateStream();
    if (state.player) state.player.flush();
    renderIdleFromInfo();
    refreshInfo();
  }

  /* ------------------------------------------------------------------ */
  /* Server info polling (idle state only)                               */
  /* ------------------------------------------------------------------ */

  async function refreshInfo() {
    if (state.session) return;
    try {
      const response = await fetch('/api/info', { cache: 'no-store' });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const info = await response.json();
      if (state.session) return;
      state.info = info;
      renderIdleFromInfo();
    } catch (_) {
      if (state.session) return;
      state.info = null;
      renderIdleFromInfo();
    }
  }

  /* ------------------------------------------------------------------ */
  /* Volume / mute / latency controls                                    */
  /* ------------------------------------------------------------------ */

  function updateMediaUi(enabled) {
    const row = $('mediaRow');
    if (!row) return;
    row.dataset.disabled = enabled ? 'false' : 'true';
    row.querySelectorAll('button').forEach((button) => {
      button.disabled = !enabled;
    });
  }

  function sendMediaAction(action, label) {
    const ws = state.ws;
    if (!state.session || !ws || ws.readyState !== WebSocket.OPEN) {
      showToast('Start listening first — media controls need a live link to your PC.', true);
      return;
    }
    try {
      ws.send(JSON.stringify({ type: 'media', action }));
      showToast(`${label} sent to your PC.`);
    } catch (_) {
      showToast('Could not reach your PC.', true);
    }
  }

  function updateVolumeUi() {
    const slider = $('volume');
    const percent = Math.round(state.volume * 100);
    slider.value = String(state.volume);
    slider.style.setProperty('--fill', `${percent}%`);
    $('volumeOut').textContent = `${percent}%`;
    const muteBtn = $('muteBtn');
    muteBtn.setAttribute('aria-pressed', state.muted ? 'true' : 'false');
    muteBtn.setAttribute('aria-label', state.muted ? 'Unmute' : 'Mute');
  }

  function wireControls() {
    $('listenBtn').addEventListener('click', () => {
      if (state.session) endSession();
      else beginSession();
    });

    const slider = $('volume');
    slider.addEventListener('input', () => {
      const value = parseFloat(slider.value);
      state.volume = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.8;
      store.set('aa_volume', state.volume);
      if (state.muted && state.volume > 0) {
        state.muted = false;
        store.set('aa_muted', '0');
      }
      updateVolumeUi();
      if (state.player) state.player.applyVolume(false);
    });

    $('muteBtn').addEventListener('click', () => {
      state.muted = !state.muted;
      store.set('aa_muted', state.muted ? '1' : '0');
      updateVolumeUi();
      if (state.player) state.player.applyVolume(false);
    });

    // Remote media transport: these send a small JSON command over the live
    // WebSocket; the PC presses its own Next / Previous / Play-Pause media key.
    $('prevBtn').addEventListener('click', () => sendMediaAction('previous', 'Previous track'));
    $('playPauseBtn').addEventListener('click', () => sendMediaAction('playpause', 'Play / pause'));
    $('nextBtn').addEventListener('click', () => sendMediaAction('next', 'Next track'));

    document.querySelectorAll('#latencySeg button').forEach((button) => {
      button.addEventListener('click', () => {
        const mode = button.dataset.latency;
        if (!LATENCY[mode]) return;
        state.latency = mode;
        store.set('aa_latency', mode);
        document.querySelectorAll('#latencySeg button').forEach((b) => b.classList.toggle('active', b === button));
        if (state.player) state.player.setLatency(mode);
        state.playerStats.prebufferMs = LATENCY[mode].prebufferMs;
        if (state.streamActive) updateLiveStatsUi();
      });
    });
  }

  /* ------------------------------------------------------------------ */
  /* Canvas visualizer                                                   */
  /* ------------------------------------------------------------------ */

  const BAR_COUNT = 64;
  const barLevels = new Float32Array(BAR_COUNT);
  const barRgb = [];
  for (let i = 0; i < BAR_COUNT; i++) {
    const angle = (i / BAR_COUNT) * Math.PI * 2 - Math.PI / 2;
    const t = (Math.cos(angle + Math.PI / 2) + 1) / 2;
    const from = [140, 108, 255];
    const to = [58, 228, 246];
    barRgb.push([
      Math.round(from[0] + (to[0] - from[0]) * t),
      Math.round(from[1] + (to[1] - from[1]) * t),
      Math.round(from[2] + (to[2] - from[2]) * t),
    ]);
  }

  let canvasSize = { w: 0, h: 0, dpr: 1 };

  function currentView() {
    if (state.session) {
      if (state.streamActive && state.wsState === 'open') return 'live';
      if (state.wsState === 'open') return 'waiting';
      if (state.wsState === 'reconnecting') return 'connecting';
      return 'connecting';
    }
    return state.info && state.info.active ? 'available' : 'idle';
  }

  function drawVisualizer(nowMs) {
    const canvas = $('viz');
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.width < 8 || rect.height < 8) return;

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    if (canvasSize.w !== rect.width || canvasSize.h !== rect.height || canvasSize.dpr !== dpr) {
      canvas.width = Math.round(rect.width * dpr);
      canvas.height = Math.round(rect.height * dpr);
      canvasSize = { w: rect.width, h: rect.height, dpr };
    }

    const c = canvas.getContext('2d');
    const w = canvasSize.w;
    const h = canvasSize.h;
    c.setTransform(dpr, 0, 0, dpr, 0, 0);
    c.clearRect(0, 0, w, h);

    const cx = w / 2;
    const cy = h / 2;
    const size = Math.min(w, h);
    const t = nowMs / 1000;
    const view = currentView();
    const spectrum = view === 'live' && state.player ? state.player.spectrum() : null;

    const innerR = size * 0.272;
    const maxLen = size * 0.158;
    const barBase = innerR + size * 0.01;
    const sweep = (t * (view === 'waiting' ? 1.5 : 0.9)) % (Math.PI * 2);

    // Soft halo behind the ring.
    let energy = 0;
    if (spectrum && spectrum.length) {
      const bins = [2, 4, 8, 16, 32, 64, 96];
      for (const b of bins) energy += (spectrum[Math.min(b, spectrum.length - 1)] || 0) / 255;
      energy /= bins.length;
    }
    const halo = c.createRadialGradient(cx, cy, innerR * 0.5, cx, cy, innerR + maxLen * 1.25);
    halo.addColorStop(0, `rgba(124, 92, 255, ${0.15 + energy * 0.16})`);
    halo.addColorStop(0.58, `rgba(52, 160, 255, ${0.06 + energy * 0.1})`);
    halo.addColorStop(1, 'rgba(8, 14, 34, 0)');
    c.fillStyle = halo;
    c.beginPath();
    c.arc(cx, cy, innerR + maxLen * 1.3, 0, Math.PI * 2);
    c.fill();

    // Faint guide rings.
    c.lineWidth = 1;
    c.strokeStyle = 'rgba(255, 255, 255, 0.06)';
    c.beginPath();
    c.arc(cx, cy, innerR * 0.88, 0, Math.PI * 2);
    c.stroke();
    c.strokeStyle = 'rgba(255, 255, 255, 0.035)';
    c.beginPath();
    c.arc(cx, cy, barBase + maxLen, 0, Math.PI * 2);
    c.stroke();

    c.lineCap = 'round';
    const liveSpeed = 0.34;
    const idleSpeed = 0.1;

    for (let i = 0; i < BAR_COUNT; i++) {
      const angle = (i / BAR_COUNT) * Math.PI * 2 - Math.PI / 2;
      let target;

      if (view === 'live' && spectrum) {
        const frac = i / (BAR_COUNT - 1);
        const bin = Math.min(spectrum.length - 1, Math.floor(Math.pow(frac, 1.9) * 138) + 1);
        const raw = (spectrum[bin] || 0) / 255;
        target = Math.pow(raw, 1.45) * (0.62 + frac * 0.42) + 0.075;
      } else if (view === 'available') {
        target = 0.2 + 0.085 * Math.sin(t * 2.1 + i * 0.42) + 0.045 * Math.sin(t * 1.05 - i * 0.24);
      } else if (view === 'waiting') {
        const delta = angle - sweep;
        const lobe = Math.pow(Math.max(0, Math.cos(delta)), 7);
        const secondary = Math.pow(Math.max(0, Math.cos(delta - Math.PI)), 10) * 0.35;
        target = 0.11 + 0.52 * lobe + secondary;
      } else if (view === 'connecting') {
        const delta = angle - sweep;
        target = 0.1 + 0.36 * Math.pow(Math.max(0, Math.cos(delta)), 5) + 0.18 * Math.pow(Math.max(0, Math.cos(delta - Math.PI)), 5);
      } else {
        target = 0.1 + 0.055 * Math.sin(t * 1.55 + i * 0.5) + 0.03 * Math.sin(t * 0.9 - i * 0.27);
      }

      const speed = view === 'live' ? liveSpeed : idleSpeed;
      barLevels[i] += (target - barLevels[i]) * speed;
      const level = Math.max(0.02, Math.min(1.12, barLevels[i]));

      const cos = Math.cos(angle);
      const sin = Math.sin(angle);
      const x0 = cx + cos * barBase;
      const y0 = cy + sin * barBase;
      const length = Math.max(size * 0.014, level * maxLen);
      const x1 = cx + cos * (barBase + length);
      const y1 = cy + sin * (barBase + length);
      const width = Math.max(2, size * (0.0102 + 0.0032 * level));

      // Track underneath.
      c.lineWidth = width;
      c.strokeStyle = 'rgba(255, 255, 255, 0.055)';
      c.beginPath();
      c.moveTo(x0, y0);
      c.lineTo(cx + cos * (barBase + maxLen), cy + sin * (barBase + maxLen));
      c.stroke();

      // Active bar.
      const rgb = barRgb[i];
      const alpha = 0.52 + 0.48 * Math.min(1, level * 1.5);
      c.strokeStyle = `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${alpha.toFixed(3)})`;
      c.beginPath();
      c.moveTo(x0, y0);
      c.lineTo(x1, y1);
      c.stroke();
    }

    // Orbiting spark for waiting / connecting states.
    if (view === 'waiting' || view === 'connecting') {
      const radius = barBase + maxLen + size * 0.03;
      const x = cx + Math.cos(sweep) * radius;
      const y = cy + Math.sin(sweep) * radius;
      const spark = c.createRadialGradient(x, y, 0, x, y, size * 0.034);
      spark.addColorStop(0, 'rgba(160, 220, 255, 0.95)');
      spark.addColorStop(0.35, 'rgba(110, 140, 255, 0.55)');
      spark.addColorStop(1, 'rgba(110, 140, 255, 0)');
      c.fillStyle = spark;
      c.beginPath();
      c.arc(x, y, size * 0.034, 0, Math.PI * 2);
      c.fill();
      c.fillStyle = '#EAF7FF';
      c.beginPath();
      c.arc(x, y, Math.max(1.6, size * 0.007), 0, Math.PI * 2);
      c.fill();
    }
  }

  function startVisualizer() {
    const loop = (now) => {
      drawVisualizer(now);
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
  }

  /* ------------------------------------------------------------------ */
  /* Periodic stats                                                      */
  /* ------------------------------------------------------------------ */

  function tickStats() {
    if (!state.session || !state.streamActive) {
      state.stats.windowBytes = 0;
      return;
    }
    const bytes = state.stats.windowBytes;
    state.stats.windowBytes = 0;
    const instantKbps = (bytes * 8) / 1000 / 0.5;
    state.stats.kbps = state.stats.kbps > 0 ? state.stats.kbps * 0.45 + instantKbps * 0.55 : instantKbps;
    updateLiveStatsUi();
  }

  /* ------------------------------------------------------------------ */
  /* Boot                                                                */
  /* ------------------------------------------------------------------ */

  function init() {
    wireControls();
    updateVolumeUi();
    document.querySelectorAll('#latencySeg button').forEach((button) => {
      button.classList.toggle('active', button.dataset.latency === state.latency);
    });
    startVisualizer();
    refreshInfo();

    setInterval(() => {
      if (!state.session) refreshInfo();
    }, 4000);
    setInterval(tickStats, 500);

    // Mobile browsers sometimes suspend audio when returning to the tab or
    // after the first tap; nudge the context when that happens.
    document.addEventListener('visibilitychange', () => {
      if (!document.hidden && state.session && state.player) state.player.resume();
    });
    window.addEventListener('pointerdown', () => {
      if (state.session && state.player) state.player.resume();
    }, { passive: true });

    window.addEventListener('beforeunload', () => {
      if (state.ws) {
        try {
          state.ws.close();
        } catch (_) {
          /* noop */
        }
      }
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
