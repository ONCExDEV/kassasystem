// Camera and barcode reading. What is visible in the frame is exactly what is
// read. The camera stays on while looking at a product, because phones may ask
// for permission again each time it is started.

const FORMATS = ['EAN13', 'EAN8', 'UPCA', 'UPCE', 'Code128', 'Code39'];
const SURE = ['EAN13', 'EAN8', 'UPCA']; // a check digit; others must be read twice
const MAX_ZOOM = 5;
const KEEP_CAMERA = 5 * 60 * 1000; // after leaving the scan screen

/**
 * Second try for a blurred or dark picture. Bars run from top to bottom, so
 * averaging rows removes noise without harming them; after that the edges
 * between the bars are made stronger. Gives a picture of twice the width.
 */
function clearer(picture, spread, strength) {
  const { width: w, height: h, data } = picture;
  const BAND = 10, ROWS = 4;
  const bands = Math.floor(h / BAND);
  const out = new ImageData(w * 2, bands * ROWS);
  const line = new Float32Array(w), sums = new Float32Array(w + 1), sharp = new Float32Array(w);
  for (let b = 0; b < bands; b++) {
    line.fill(0);
    for (let y = b * BAND; y < (b + 1) * BAND; y++) {
      for (let x = 0, i = y * w * 4; x < w; x++, i += 4) line[x] += data[i] + 2 * data[i + 1] + data[i + 2];
    }
    for (let x = 0; x < w; x++) sums[x + 1] = sums[x] + line[x];
    for (let x = 0; x < w; x++) {
      const from = Math.max(0, x - spread), to = Math.min(w, x + spread + 1);
      const around = (sums[to] - sums[from]) / (to - from);
      sharp[x] = (around + strength * (line[x] - around)) / (4 * BAND);
    }
    for (let x = 0; x < w * 2; x++) {
      const at = x >> 1;
      const v = x & 1 && at + 1 < w ? (sharp[at] + sharp[at + 1]) / 2 : sharp[at];
      for (let row = 0; row < ROWS; row++) {
        const o = ((b * ROWS + row) * w * 2 + x) * 4;
        out.data[o] = out.data[o + 1] = out.data[o + 2] = v;
        out.data[o + 3] = 255;
      }
    }
  }
  return out;
}

const SHARPEN = [[2, 14], [3, 14], [5, 8], [2, 8], [8, 8]]; // [spread, strength], chosen by measuring

async function readCodes(picture, round) {
  const options = { formats: FORMATS, tryHarder: true, tryInvert: false, maxNumberOfSymbols: 4 };
  const good = list => list.filter(c => c.isValid && c.text);
  const plain = good(await ZXingWASM.readBarcodes(picture, options));
  if (plain.length) return { codes: plain, width: picture.width, height: picture.height, way: 'plain' };
  const way = round % SHARPEN.length;
  const better = clearer(picture, ...SHARPEN[way]);
  const codes = good(await ZXingWASM.readBarcodes(better, options));
  return { codes, width: better.width, height: better.height, way };
}

const Scanner = {
  onCode: () => {},
  onState: () => {}, // 'starting', 'ready' or an error name
  stream: null,
  track: null,
  starting: null,
  active: false, // the scan screen is showing
  hardware: null, // { min, max } when the camera can zoom by itself
  zoom: 2,
  torch: false,
  offTimer: null,
  last: { text: '', seen: 0 }, // the code in view, so it is reported once
  candidate: { text: '', seen: 0, way: null },

  load() {
    const version = document.body.dataset.version;
    return ZXingWASM.prepareZXingModule({
      overrides: { locateFile: (file, dir) => file.endsWith('.wasm') ? '/js/vendor/zxing_reader.wasm?v=' + version : dir + file },
      fireImmediately: true
    });
  },

  async show() {
    this.active = true;
    clearTimeout(this.offTimer);
    // A code that is still in view after coming back does not count again.
    this.last.seen = Date.now();
    if (!this.alive()) await this.open();
    else this.video().play().catch(() => {});
    this.loop();
  },

  hide() {
    this.active = false;
    clearTimeout(this.offTimer);
    this.offTimer = setTimeout(() => this.close(), KEEP_CAMERA);
  },

  video() { return document.getElementById('scan-video'); },
  alive() { return !!this.track && this.track.readyState === 'live'; },

  open() {
    if (!this.starting) this.starting = this.openOnce().finally(() => { this.starting = null; });
    return this.starting;
  },

  async openOnce() {
    if (!window.isSecureContext || !navigator.mediaDevices) return this.onState('insecure');
    this.onState('starting');
    try {
      this.close();
      await this.load();
      this.stream = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { facingMode: 'environment', width: { ideal: 1920 }, height: { ideal: 1080 } }
      });
      this.track = this.stream.getVideoTracks()[0];
      const video = this.video();
      video.srcObject = this.stream;
      await video.play().catch(() => {});
      const can = this.abilities();
      this.hardware = can.zoom && can.zoom.max > 1 ? can.zoom : null;
      if (can.focusMode && can.focusMode.includes('continuous')) this.ask({ focusMode: 'continuous' }).catch(() => {});
      this.setZoom(this.zoom);
      this.onState('ready');
    } catch (err) {
      this.close();
      this.onState(err && err.name ? err.name : 'Error');
    }
  },

  close() {
    if (this.stream) this.stream.getTracks().forEach(t => t.stop());
    this.stream = null;
    this.track = null;
    this.torch = false;
  },

  abilities() {
    try { return this.track.getCapabilities ? this.track.getCapabilities() : {}; } catch (err) { return {}; }
  },
  ask(wish) {
    return this.track ? this.track.applyConstraints({ advanced: [wish] }) : Promise.reject(new Error('off'));
  },

  canTorch() { return this.alive() && !!this.abilities().torch; },
  async setTorch(on) {
    try { await this.ask({ torch: on }); this.torch = on; } catch (err) { this.torch = false; }
    return this.torch;
  },

  maxZoom() { return this.hardware ? Math.min(MAX_ZOOM, this.hardware.max) : MAX_ZOOM; },
  digital() { return this.hardware ? 1 : this.zoom; },
  setZoom(value) {
    this.zoom = Math.min(this.maxZoom(), Math.max(1, value));
    this.video().style.transform = 'scale(' + this.digital() + ')';
    // Moving the slider gives many values; only the newest one matters.
    if (this.hardware && !this.zooming) {
      const wanted = this.zoom;
      this.zooming = this.ask({ zoom: Math.max(this.hardware.min, wanted) }).catch(() => {
        this.hardware = null; // promised but not possible: enlarge the picture ourselves
      }).then(() => {
        this.zooming = null;
        if (this.zoom !== wanted || !this.hardware) this.setZoom(this.zoom);
      });
    }
    return this.zoom;
  },

  /** The visible part of the camera picture. */
  visible() {
    const v = this.video();
    const fw = v.parentElement.clientWidth, fh = v.parentElement.clientHeight;
    const scale = Math.max(fw / v.videoWidth, fh / v.videoHeight) * this.digital();
    const w = fw / scale, h = fh / scale;
    return { x: (v.videoWidth - w) / 2, y: (v.videoHeight - h) / 2, w, h };
  },

  async loop() {
    if (this.looping) return;
    this.looping = true;
    let round = 0;
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    while (this.active) {
      const v = this.video();
      if (this.alive() && v.readyState >= 2 && v.videoWidth && !document.hidden) {
        try {
          const p = this.visible();
          const shrink = Math.min(1, 1280 / p.w);
          canvas.width = Math.round(p.w * shrink);
          canvas.height = Math.round(p.h * shrink);
          ctx.drawImage(v, p.x, p.y, p.w, p.h, 0, 0, canvas.width, canvas.height);
          const picture = ctx.getImageData(0, 0, canvas.width, canvas.height);
          this.found(await readCodes(picture, round++));
        } catch (err) {
          console.error(err);
        }
      }
      await new Promise(r => setTimeout(r, 50));
    }
    this.looping = false;
  },

  found({ codes, width, height, way }) {
    if (!codes.length || !this.active) return;
    const off = c => {
      const p = c.position;
      const x = (p.topLeft.x + p.bottomRight.x) / 2 - width / 2;
      const y = (p.topLeft.y + p.bottomRight.y) / 2 - height / 2;
      return x * x + y * y;
    };
    const best = codes.reduce((a, b) => off(b) < off(a) ? b : a); // closest to the middle
    const now = Date.now();
    if (best.text === this.last.text && now - this.last.seen < 1500) { this.last.seen = now; return; }
    // Sharpening can turn a blurred code into a wrong one, so such a code only
    // counts when a different way of reading gives the same.
    if (way !== 'plain' || !SURE.includes(best.format)) {
      const c = this.candidate;
      const same = c.text === best.text && now - c.seen < 1500;
      if (!same || (way !== 'plain' && c.way === way)) {
        if (!same) this.candidate = { text: best.text, seen: now, way };
        return;
      }
    }
    this.candidate = { text: '', seen: 0, way: null };
    this.last = { text: best.text, seen: now };
    this.onCode(best.text);
  }
};

// Back from another app: the phone may have taken the camera away.
document.addEventListener('visibilitychange', () => {
  if (!document.hidden && Scanner.active) Scanner.show();
});

const Beep = {
  ctx: null,
  // Phones only allow sound after the first touch.
  unlock() {
    const Audio = window.AudioContext || window.webkitAudioContext;
    if (!this.ctx && Audio) this.ctx = new Audio();
    if (this.ctx && this.ctx.state !== 'running') this.ctx.resume().catch(() => {});
  },
  play(good = true) {
    if (navigator.vibrate) navigator.vibrate(good ? 60 : [120, 80, 120]);
    if (!this.ctx || this.ctx.state !== 'running') return;
    const tone = this.ctx.createOscillator(), volume = this.ctx.createGain(), now = this.ctx.currentTime;
    tone.frequency.value = good ? 1900 : 320;
    volume.gain.setValueAtTime(0.15, now);
    volume.gain.exponentialRampToValueAtTime(0.001, now + (good ? 0.12 : 0.4));
    tone.connect(volume).connect(this.ctx.destination);
    tone.start(now);
    tone.stop(now + (good ? 0.13 : 0.41));
  }
};
document.addEventListener('click', () => Beep.unlock());
