// Bridge between the web views and the Rust app, plus shared widgets.

const send = (t, extra = {}) => {
  const msg = JSON.stringify({ t, ...extra });
  if (window.ipc) window.ipc.postMessage(msg);
  else console.log('ipc', msg); // opened in a plain browser for design work
};
const set = (patch) => {
  // Optimistic: reflect immediately, Rust confirms with a full update.
  if (clanker.state) {
    Object.assign(clanker.state.settings, patch);
    clanker.emit();
  }
  send('set', { patch });
};

window.clanker = {
  state: null,
  subs: [],
  update(s) { this.state = s; this.emit(); },
  emit() { for (const f of this.subs) f(this.state); },
  on(f) { this.subs.push(f); if (this.state) f(this.state); },
  key() {}, live() {}, expand() {}, notice() {}, shortcut() {}, go() {}, appear() {},
};

addEventListener('DOMContentLoaded', () => send('ready'));

// WKWebView ignores -webkit-app-region, so elements marked data-drag ask the
// native window to start a move instead.
addEventListener('mousedown', (e) => {
  if (e.button !== 0 || !e.target.closest('[data-drag]')) return;
  if (e.target.closest('button, input, select, textarea, a, [role=slider], .pad, .sw, .row')) return;
  send('drag');
});

const $ = (sel, root = document) => root.querySelector(sel);
const h = (tag, attrs = {}, ...kids) => {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'style' && typeof v === 'object') for (const [p, x] of Object.entries(v)) { if (p.startsWith('--')) el.style.setProperty(p, x); else el.style[p] = x; }
    else if (v !== undefined && v !== null && v !== false) el.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat()) if (kid != null) el.append(kid.nodeType ? kid : document.createTextNode(kid));
  return el;
};
const fmt = (n) => Number(n || 0).toLocaleString('en-US');

// Icons (24px, currentColor)
const svg = (d, extra = '') =>
  `<svg viewBox="0 0 24 24" width="24" height="24" fill="currentColor" ${extra}>${d}</svg>`;
const ICONS = {
  speaker: svg('<path d="M4 9h3l5-4v14l-5-4H4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18 6a8.5 8.5 0 0 1 0 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>'),
  mouse: svg('<rect x="6" y="2.5" width="12" height="19" rx="6"/><path d="M12 3v6" stroke="#0000" />'),
  keys: svg('<rect x="2" y="6" width="20" height="12" rx="2.5"/><g fill="#1c0f06"><rect x="4.5" y="8.5" width="2" height="2" rx=".4"/><rect x="8" y="8.5" width="2" height="2" rx=".4"/><rect x="11.5" y="8.5" width="2" height="2" rx=".4"/><rect x="15" y="8.5" width="2" height="2" rx=".4"/><rect x="18" y="8.5" width="1.6" height="2" rx=".4"/><rect x="4.5" y="12" width="2" height="2" rx=".4"/><rect x="8" y="12" width="2" height="2" rx=".4"/><rect x="11.5" y="12" width="2" height="2" rx=".4"/><rect x="15" y="12" width="4.6" height="2" rx=".4"/><rect x="7" y="15" width="10" height="1.6" rx=".4"/></g>'),
  power: svg('<path d="M12 3v8" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/><path d="M7 6.3a7.5 7.5 0 1 0 10 0" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/>'),
  gear: svg('<path d="M10.3 2h3.4l.5 2.6 1.8.8 2.2-1.5 2.4 2.4-1.5 2.2.8 1.8 2.6.5v3.4l-2.6.5-.8 1.8 1.5 2.2-2.4 2.4-2.2-1.5-1.8.8-.5 2.6h-3.4l-.5-2.6-1.8-.8-2.2 1.5-2.4-2.4 1.5-2.2-.8-1.8L2 13.7v-3.4l2.6-.5.8-1.8-1.5-2.2 2.4-2.4 2.2 1.5 1.8-.8z"/><circle cx="12" cy="12" r="3.4" fill="var(--bg, #17110e)"/>'),
  spatial: svg('<rect x="2" y="4" width="9" height="16" rx="2"/><rect x="13" y="4" width="9" height="16" rx="2"/><circle cx="6.5" cy="14" r="2.4" fill="#1c0f06"/><circle cx="17.5" cy="14" r="2.4" fill="#1c0f06"/><circle cx="6.5" cy="8" r="1.2" fill="#1c0f06"/><circle cx="17.5" cy="8" r="1.2" fill="#1c0f06"/>'),
  sound: svg('<path d="M3 7h12M3 12h18M3 17h10" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/><circle cx="17" cy="7" r="2" fill="none" stroke="currentColor" stroke-width="1.8"/><circle cx="8" cy="12" r="2" fill="none" stroke="currentColor" stroke-width="1.8"/><circle cx="15" cy="17" r="2" fill="none" stroke="currentColor" stroke-width="1.8"/>'),
  grid: svg('<rect x="3" y="3" width="8" height="8" rx="2"/><rect x="13" y="3" width="8" height="8" rx="2"/><rect x="3" y="13" width="8" height="8" rx="2"/><rect x="13" y="13" width="8" height="8" rx="2"/>'),
  hand: svg('<path d="M9 11V4.5a1.5 1.5 0 0 1 3 0V10l1-.2V8a1.5 1.5 0 0 1 3 0v2.3l.6-.1A1.5 1.5 0 0 1 19 11.5V15a7 7 0 0 1-7 7h-.6a6 6 0 0 1-4.8-2.4L3.5 15.4a1.6 1.6 0 0 1 2.4-2.1L9 15z"/>'),
  moon: svg('<path d="M20 15.5A8.5 8.5 0 0 1 8.5 4a8.5 8.5 0 1 0 11.5 11.5z"/>'),
  bars: svg('<rect x="3" y="10" width="5" height="10" rx="1.5"/><rect x="9.5" y="6" width="5" height="14" rx="1.5"/><rect x="16" y="3" width="5" height="17" rx="1.5"/>'),
  key: svg('<circle cx="12" cy="7" r="5"/><path d="M10.5 11h3v4l-1 1 1 1-1 1 1 1-1.5 2-1.5-1z"/><circle cx="12" cy="6" r="1.4" fill="#17110e"/>'),
  check: svg('<path d="M5 12.5l4.5 4.5L19 7.5" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>'),
  x: svg('<circle cx="12" cy="12" r="10"/><path d="M8.5 8.5l7 7M15.5 8.5l-7 7" stroke="#2a1e17" stroke-width="2.2" stroke-linecap="round"/>'),
  cloud: svg('<path d="M7 16a4.5 4.5 0 0 1-.4-9A6 6 0 0 1 18 8.5a3.8 3.8 0 0 1-.5 7.5z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/><path d="M8 19l-1 2M12 19l-1 2M16 19l-1 2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'),
  meme: svg('<path d="M12 2.5c5.2 0 9.5 4.3 9.5 9.5s-4.3 9.5-9.5 9.5S2.5 17.2 2.5 12 6.8 2.5 12 2.5z"/><circle cx="8.6" cy="10" r="1.6" fill="#17110e"/><circle cx="15.4" cy="10" r="1.6" fill="#17110e"/><path d="M7.2 13.6c1.2 2.4 2.9 3.6 4.8 3.6s3.6-1.2 4.8-3.6z" fill="#17110e"/>'),
  chevron: svg('<path d="M7 10l5 5 5-5" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>'),
  badge: svg('<path d="M12 1.5l2.6 2 3.2-.3.9 3.1 2.8 1.6-1 3.1 1 3.1-2.8 1.6-.9 3.1-3.2-.3-2.6 2-2.6-2-3.2.3-.9-3.1L2.5 15l1-3.1-1-3.1 2.8-1.6.9-3.1 3.2.3z"/><path d="M7.8 12.2l2.9 2.9 5.6-5.8" fill="none" stroke="#1c0f06" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>'),
};
const icon = (name) => { const s = document.createElement('span'); s.style.display = 'inline-flex'; s.innerHTML = ICONS[name]; return s; };

function toggle(get, onChange, label) {
  const el = h('button', { class: 'toggle', role: 'switch', 'aria-label': label || '' });
  el.addEventListener('click', () => onChange(!get()));
  clanker.on(() => el.setAttribute('aria-checked', String(!!get())));
  return el;
}

function seg(options, get, onChange) {
  const thumb = h('span', { class: 'thumb' });
  const el = h('div', { class: 'seg', role: 'group' }, thumb);
  const btns = options.map(([value, label]) => {
    const b = h('button', { onclick: () => onChange(value) }, label);
    el.append(b);
    return [value, b];
  });
  const place = () => {
    const on = btns.find(([v]) => get() === v);
    thumb.style.opacity = on ? 1 : 0;
    if (!on || !on[1].offsetWidth) return;
    thumb.style.width = `${on[1].offsetWidth}px`;
    thumb.style.transform = `translateX(${on[1].offsetLeft}px)`;
  };
  clanker.on(() => {
    btns.forEach(([v, b]) => b.setAttribute('aria-pressed', String(get() === v)));
    place();
  });
  // Place without animating first, then let it glide.
  requestAnimationFrame(() => { place(); requestAnimationFrame(() => el.classList.add('ready')); });
  new ResizeObserver(place).observe(el);
  return el;
}

/// Animate a freshly built element in (page changes, panels).
const rise = (el, delay = 0) => el.animate(
  [{ opacity: 0, transform: 'translateY(8px)' }, { opacity: 1, transform: 'none' }],
  { duration: 320, delay, easing: 'cubic-bezier(.32,.72,0,1)', fill: 'backwards' });

function volumeBar(get, onChange) {
  const fill = h('div', { class: 'fill' });
  const el = h('div', { class: 'vol', role: 'slider', 'aria-label': 'Volume' }, fill);
  el.insertAdjacentHTML('beforeend', ICONS.speaker.replace('width="24" height="24"', 'width="18" height="18"'));
  const at = (e) => {
    const r = el.getBoundingClientRect();
    onChange(Math.round(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * 100) / 100);
  };
  el.addEventListener('pointerdown', (e) => { el.setPointerCapture(e.pointerId); el.classList.add('dragging'); at(e); });
  el.addEventListener('pointermove', (e) => { if (e.buttons) at(e); });
  el.addEventListener('pointerup', () => el.classList.remove('dragging'));
  clanker.on(() => { fill.style.width = `${Math.max(get() * 100, 0)}%`; });
  return el;
}

// The tone pad: x is Thock..Clack, y is Warm..Bright. Same feel as the original.
function tonePad(opts = {}) {
  const canvas = h('canvas');
  const el = h('div', { class: 'pad', tabindex: 0, 'aria-label': 'Tone' }, canvas,
    h('span', { class: 'pl t' }, 'Bright'), h('span', { class: 'pl b' }, 'Warm'),
    h('span', { class: 'pl l' }, 'Thock'), h('span', { class: 'pl r' }, 'Clack'));
  const cols = opts.cols || 9, rows = opts.rows || 7;
  // The knob eases toward the setting each frame instead of jumping.
  let cur = null, raf = 0;
  const draw = () => {
    const s = clanker.state?.settings; if (!s) return;
    const target = [s.tone_x, s.tone_y];
    cur = cur || target.slice();
    cur[0] += (target[0] - cur[0]) * 0.35;
    cur[1] += (target[1] - cur[1]) * 0.35;
    if (Math.abs(target[0] - cur[0]) + Math.abs(target[1] - cur[1]) > 0.002) raf = requestAnimationFrame(draw);
    else { cur = target.slice(); raf = 0; }
    const r = el.getBoundingClientRect(), dpr = devicePixelRatio || 1;
    if (canvas.width !== Math.round(r.width * dpr)) { canvas.width = r.width * dpr; canvas.height = r.height * dpr; }
    const c = canvas.getContext('2d'); c.setTransform(dpr, 0, 0, dpr, 0, 0); c.clearRect(0, 0, r.width, r.height);
    const pad = 14, w = r.width - pad * 2, ht = r.height - pad * 2;
    const kx = pad + (cur[0] + 1) / 2 * w, ky = pad + (1 - (cur[1] + 1) / 2) * ht;
    c.strokeStyle = 'rgba(255,178,122,.26)'; c.lineWidth = 1;
    c.beginPath(); c.moveTo(r.width / 2, pad - 4); c.lineTo(r.width / 2, r.height - pad + 4);
    c.moveTo(pad - 4, r.height / 2); c.lineTo(r.width - pad + 4, r.height / 2); c.stroke();
    for (let i = 0; i < cols; i++) for (let j = 0; j < rows; j++) {
      const x = pad + i / (cols - 1) * w, y = pad + j / (rows - 1) * ht;
      const d = Math.hypot(x - kx, y - ky), near = Math.max(0, 1 - d / 60);
      c.globalAlpha = 0.3 + near * 0.6;
      c.fillStyle = '#ffb27a';
      c.beginPath(); c.arc(x, y, 1.6 + near * 1.2, 0, 7); c.fill();
    }
    c.globalAlpha = 1; c.fillStyle = '#ff7a1a';
    c.beginPath(); c.arc(kx, ky, opts.knob || 13, 0, 7); c.fill();
  };
  const at = (e) => {
    const r = el.getBoundingClientRect(), pad = 14;
    const x = (e.clientX - r.left - pad) / (r.width - pad * 2) * 2 - 1;
    const y = 1 - (e.clientY - r.top - pad) / (r.height - pad * 2) * 2;
    const q = (v) => Math.max(-1, Math.min(1, +v.toFixed(2)));
    set({ tone_x: q(x), tone_y: q(y) });
  };
  el.addEventListener('pointerdown', (e) => { el.setPointerCapture(e.pointerId); at(e); });
  el.addEventListener('pointermove', (e) => { if (e.buttons) at(e); });
  el.addEventListener('dblclick', () => set({ tone_x: 0, tone_y: 0 }));
  el.addEventListener('keydown', (e) => {
    const s = clanker.state.settings, step = 0.1;
    const m = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] }[e.key];
    if (!m) return;
    e.preventDefault();
    const q = (v) => Math.max(-1, Math.min(1, +v.toFixed(2)));
    set({ tone_x: q(s.tone_x + m[0]), tone_y: q(s.tone_y + m[1]) });
  });
  // Draw now (so it never shows empty), then keep easing on animation frames.
  const kick = () => { if (!raf) draw(); };
  clanker.on(kick);
  new ResizeObserver(() => { cur = null; kick(); }).observe(el);
  return el;
}

function swatch(color) { const s = h('span', { class: 'swatch' }); s.style.setProperty('--c', color); return s; }

// Press and hold to hear the press, let go for the release.
function previewable(el, id) {
  el.addEventListener('pointerdown', () => send('preview', { id, up: false }));
  el.addEventListener('pointerup', () => send('preview', { id, up: true }));
  return el;
}

// The keyboard layout, matching the original's.
const KB_ROWS = [
  [['Escape','esc',1,'mod'],...Array.from({length:12},(_,i)=>[`F${i+1}`,`F${i+1}`,1,'mod']),['Delete','del',2,'mod']],
  [['Backquote','`',1],...'1234567890'.split('').map(d=>[`Digit${d}`,d,1]),['Minus','-',1],['Equal','=',1],['Backspace','delete',2,'mod']],
  [['Tab','tab',1.5,'mod'],...'QWERTYUIOP'.split('').map(k=>[`Key${k}`,k,1]),['BracketLeft','[',1],['BracketRight',']',1],['Backslash','\\',1.5]],
  [['CapsLock','caps',1.75,'mod'],...'ASDFGHJKL'.split('').map(k=>[`Key${k}`,k,1]),['Semicolon',';',1],['Quote',"'",1],['Enter','return',2.25,'mod']],
  [['ShiftLeft','shift',2.25,'mod'],...'ZXCVBNM'.split('').map(k=>[`Key${k}`,k,1]),['Comma',',',1],['Period','.',1],['Slash','/',1],['ShiftRight','shift',1.75,'mod'],['ArrowUp','↑',1,'mod']],
  [['Fn','fn',1,'mod'],['ControlLeft','⌃',1,'mod'],['AltLeft','⌥',1,'mod'],['MetaLeft','⌘',1.25,'mod'],['Space','',5.75,'wide'],['MetaRight','⌘',1.25,'mod'],['AltRight','⌥',.75,'mod'],['ArrowLeft','←',1,'mod'],['ArrowDown','↓',1,'mod'],['ArrowRight','→',1,'mod']],
];

// A keyboard that lights up; returns the element. `labels` shows legends.
function miniKeyboard({ labels = false, className = 'kb' } = {}) {
  const el = h('div', { class: className });
  const keys = new Map();
  for (const row of KB_ROWS) {
    const r = h('div', { class: 'kb-row' });
    for (const [code, label, w = 1, kind = 'key'] of row) {
      const k = h('div', { class: `kb-key kb-${kind}`, style: { flex: `${w} 1 0` } }, labels ? label : '');
      r.append(k);
      if (!keys.has(code)) keys.set(code, []);
      keys.get(code).push(k);
    }
    el.append(r);
  }
  el.light = (code, down) => (keys.get(code) || []).forEach((k) => k.classList.toggle('on', down));
  return el;
}
