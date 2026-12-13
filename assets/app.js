/* Ham dung chung cho moi trang giao dien LCOJ-Judge. */
async function api(path, opts) {
  const o = Object.assign({ credentials: 'same-origin' }, opts || {});
  if (o.json !== undefined) {
    o.method = o.method || 'POST';
    o.headers = Object.assign({ 'Content-Type': 'application/json' }, o.headers || {});
    o.body = JSON.stringify(o.json);
  }
  const r = await fetch(path, o);
  const ct = r.headers.get('content-type') || '';
  const data = ct.indexOf('json') >= 0 ? await r.json() : await r.text();
  if (!r.ok) {
    const msg = (data && data.error) ? data.error : (typeof data === 'string' && data ? data : r.statusText);
    const e = new Error(msg);
    e.status = r.status;
    throw e;
  }
  return data;
}

function esc(s) {
  return String(s === null || s === undefined ? '' : s)
    .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function pad2(n) { return n < 10 ? '0' + n : '' + n; }

/* Render cong thong toan KaTeX (offline) trong mot the. Bo qua pre/code/
   textarea/script/style de khong bien dang du lieu mau Sample Input/Output. */
function lcojRenderMath(el) {
  if (!el || typeof window.renderMathInElement !== 'function') return;
  try {
    window.renderMathInElement(el, {
      delimiters: [
        { left: '$$', right: '$$', display: true },
        { left: '$', right: '$', display: false },
        { left: '\\[', right: '\\]', display: true },
        { left: '\\(', right: '\\)', display: false }
      ],
      ignoredTags: ['pre', 'code', 'textarea', 'script', 'style']
    });
  } catch (e) {
    console.warn('[katex]', e);
  }
}
window.lcojRenderMath = lcojRenderMath;

function fmtDur(sec) {
  sec = Math.max(0, Math.floor(sec));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  return pad2(h) + ':' + pad2(m) + ':' + pad2(s);
}

function fmtDate(ts) {
  if (!ts) return '';
  const d = new Date(ts * 1000);
  return d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate()) + ' ' +
    pad2(d.getHours()) + ':' + pad2(d.getMinutes()) + ':' + pad2(d.getSeconds());
}

function toLocalInput(ts) {
  if (!ts) return '';
  const d = new Date(ts * 1000);
  return d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate()) + 'T' +
    pad2(d.getHours()) + ':' + pad2(d.getMinutes());
}

function fromLocalInput(v) {
  if (!v) return null;
  const t = new Date(v).getTime();
  return isNaN(t) ? null : Math.floor(t / 1000);
}

function fmtBytes(n) {
  if (n < 1024) return n + ' B';
  if (n < 1048576) return (n / 1024).toFixed(1) + ' KB';
  return (n / 1048576).toFixed(1) + ' MB';
}

function badge(status) {
  return '<span class="badge ' + esc(status) + '">' + esc(status) + '</span>';
}

/* Hien form dang nhap trong phan tu `box`; goi onOk(user) khi da dang nhap dung vai tro. */
async function requireLogin(box, role, onOk) {
  try {
    const me = await api('/api/me');
    if (role && me.role !== role) throw new Error('role');
    box.classList.add('hidden');
    onOk(me);
    return;
  } catch (e) { /* hien form */ }
  box.classList.remove('hidden');
  box.innerHTML =
    '<div class="card loginbox"><h2>Đăng nhập</h2>' +
    '<input id="lg_user" placeholder="SBD / Tên đăng nhập" autocomplete="username">' +
    '<input id="lg_pass" type="password" placeholder="Mật khẩu" autocomplete="current-password">' +
    '<button id="lg_btn">Đăng nhập</button> <span id="lg_err" class="err"></span></div>';
  const go = async () => {
    try {
      const me = await api('/api/login', { json: {
        username: document.getElementById('lg_user').value,
        password: document.getElementById('lg_pass').value } });
      if (role && me.role !== role) {
        await api('/api/logout', { method: 'POST' });
        throw new Error('Tài khoản này không có quyền truy cập trang này');
      }
      location.reload();
    } catch (e) {
      document.getElementById('lg_err').textContent = e.message;
    }
  };
  document.getElementById('lg_btn').onclick = go;
  document.getElementById('lg_pass').onkeydown = (ev) => { if (ev.key === 'Enter') go(); };
}

async function doLogout() {
  try { await api('/api/logout', { method: 'POST' }); } catch (e) { /* bo qua */ }
  location.reload();
}

/* ===========================================================================
   Nang cap: trinh soan ma nguon, keo-tha tep, copy mau, nhan phien ban build.
   =========================================================================== */

/* Trinh soan co so dong: Tab/Shift+Tab thut le 4, Enter giu le, cuon dong so
   dong dong bo, Ctrl+Enter goi onEnter(). Goi: new CodeEditor(textareaEl, onEnter) */
class CodeEditor {
  constructor(ta, onEnter) {
    this.ta = ta;
    this.onEnter = onEnter;
    this.gutter = document.createElement('div');
    this.gutter.className = 'gutter';
    const wrap = document.createElement('div');
    wrap.className = 'code-editor';
    ta.parentNode.insertBefore(wrap, ta);
    wrap.appendChild(this.gutter);
    wrap.appendChild(ta);
    this.wrap = wrap;
    this.renderLines();
    ta.addEventListener('input', () => this.renderLines());
    ta.addEventListener('scroll', () => this.syncScroll());
    ta.addEventListener('keydown', (ev) => this.onKey(ev));
  }
  lineCount() {
    const lines = this.ta.value.split('\n').length;
    return Math.max(lines, 1);
  }
  renderLines() {
    const n = this.lineCount();
    let s = '';
    for (let i = 1; i <= n; i++) s += i + '\n';
    this.gutter.textContent = s;
    this.syncScroll();
  }
  syncScroll() {
    this.gutter.scrollTop = this.ta.scrollTop;
  }
  onKey(ev) {
    if ((ev.ctrlKey || ev.metaKey) && ev.key === 'Enter') {
      // Ctrl+Enter: nop bai / chay sinh test.
      ev.preventDefault();
      if (this.onEnter) this.onEnter();
      return;
    }
    if (ev.key === 'Tab') {
      ev.preventDefault();
      const ta = this.ta;
      const start = ta.selectionStart, end = ta.selectionEnd;
      if (ev.shiftKey) {
        // Shift+Tab: bo 4 dau cach dau dong (hoac dau dong dang chon).
        const ls = ta.value.lastIndexOf('\n', start - 1) + 1;
        const head = ta.value.slice(ls, start);
        const cut = head.startsWith('    ') ? 4 : (head.startsWith(' ') ? 1 : 0);
        if (cut > 0) {
          ta.value = ta.value.slice(0, ls) + ta.value.slice(ls + cut);
          ta.selectionStart = Math.max(ls, start - cut);
          ta.selectionEnd = Math.max(ls, end - cut);
        }
      } else {
        ta.value = ta.value.slice(0, start) + '    ' + ta.value.slice(end);
        ta.selectionStart = ta.selectionEnd = start + 4;
      }
      this.renderLines();
    } else if (ev.key === 'Enter') {
      // Tu dong giu muc thut le cua dong hien tai.
      ev.preventDefault();
      const ta = this.ta;
      const start = ta.selectionStart, end = ta.selectionEnd;
      const ls = ta.value.lastIndexOf('\n', start - 1) + 1;
      const lineHead = ta.value.slice(ls, start);
      const indent = (lineHead.match(/^[ \t]*/) || [''])[0];
      const extra = indent + (lineHead.trimEnd().endsWith('{') ? '    ' : '');
      ta.value = ta.value.slice(0, start) + '\n' + extra + ta.value.slice(end);
      ta.selectionStart = ta.selectionEnd = start + 1 + extra.length;
      this.renderLines();
    }
  }
}

/* Gan vung keo-tha / chon tep: onFiles(FileList) duoc goi khi co tep. */
function attachDropzone(el, hintEl, acceptRe, onFiles) {
  const handle = (files) => {
    if (!files || !files.length) return;
    const list = [];
    for (const f of files) {
      if (!acceptRe || acceptRe.test(f.name)) list.push(f);
    }
    if (list.length) onFiles(list);
  };
  ['dragenter', 'dragover'].forEach((t) => el.addEventListener(t, (ev) => {
    ev.preventDefault();
    if (hintEl) hintEl.classList.add('dragover');
    if (el.classList) el.classList.add('dragover');
  }));
  ['dragleave', 'drop'].forEach((t) => el.addEventListener(t, (ev) => {
    ev.preventDefault();
    if (hintEl) hintEl.classList.remove('dragover');
    if (el.classList) el.classList.remove('dragover');
  }));
  el.addEventListener('drop', (ev) => handle(ev.dataTransfer && ev.dataTransfer.files));
  // Keo tep vao trang van chay duoc (neu keo len component khac).
  if (hintEl) {
    hintEl.addEventListener('dragover', (ev) => ev.preventDefault());
    hintEl.addEventListener('drop', (ev) => { ev.preventDefault(); handle(ev.dataTransfer && ev.dataTransfer.files); });
  }
}

/* Doc file thanh chuoi base64 (khong kem dau tien data:). */
function fileToBase64(file) {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(',', 2)[1] || '');
    r.onerror = () => reject(r.error || new Error('doc tep that bai'));
    r.readAsDataURL(file);
  });
}

/* Sao chep text vao clipboard, hien "Da sao chep" tren nut. */
async function copyText(text, btn) {
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      await navigator.clipboard.writeText(text);
    } else {
      const ta = document.createElement('textarea');
      ta.value = text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand('copy');
      document.body.removeChild(ta);
    }
    if (btn) {
      const old = btn.textContent;
      btn.textContent = 'Da sao chep';
      setTimeout(() => { btn.textContent = old; }, 1200);
    }
  } catch (e) { /* bo qua */ }
}

/* Nhan phien ban build o goc duoi phai (goi /api/version mot lan). */
async function mountBuildWatermark() {
  const el = document.createElement('div');
  el.className = 'buildwatermark';
  document.body.appendChild(el);
  try {
    const v = await api('/api/version');
    el.textContent = 'LCOJ-Judge | build v' + v.version + '-patch (' + v.git_hash + ' - ' + v.build_date + ')';
  } catch (e) {
    el.textContent = 'LCOJ-Judge';
  }
}
if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', mountBuildWatermark);
} else {
  mountBuildWatermark();
}

/* ------------------------------------------------------------------ */
/* F1 Telemetri HUD (goc duoi phai, chi khi da dang nhap).             */
/* ------------------------------------------------------------------ */
const F1 = {
  taskId: null,
  collapsed: false,
  timerHandle: null,
  pollHandle: null,
  lang: 'cpp',
  mounted: false,
};

const F1_STATE_COLOR = {
  fastest: '#a855f7', // muc tim - dat toi da + nhanh nhat
  ac: '#22c55e',      // xanh - dat toi da diem
  pending: '#eab308', // vang - dang chấm / partial
  partial: '#eab308',
  wrong: '#ef4444',   // do - 0 diem
  none: '#cbd5e1',    // bac - chua nop
};

function f1LangBadge(lang) {
  if (lang === 'python') return { text: 'PY', color: '#eab308' };
  if (lang === 'rs' || lang === 'rust') return { text: 'RS', color: '#f8fafc' };
  return { text: 'C++', color: '#ef4444' };
}

function f1SetLang(lang) {
  F1.lang = lang || 'cpp';
  const b = f1LangBadge(F1.lang);
  const el = document.getElementById('f1hud-lang');
  if (el) {
    el.textContent = b.text;
    el.style.color = b.color;
  }
}

/* Ve sector theo che do: n<=1 progress bar; 2..5 cot; n>5 gon 4 cot. */
function f1RenderSectors(hud) {
  const box = document.getElementById('f1hud-secs');
  if (!box) return;
  const n = hud.n || 0;
  if (n <= 0) { box.innerHTML = ''; return; }

  // Che do progress (n <= 1): thanh lien, nhan PROGRESS x/y hoac 100%.
  if (n === 1) {
    const p = hud.progress || { done: 0, passed: 0, total: 0 };
    const total = p.total || 0;
    const filled = total > 0 ? Math.round((p.done / total) * 100) : 0;
    const label = total > 0 && p.done >= total
      ? '100%'
      : ('PROGRESS ' + p.done + '/' + total);
    box.className = 'f1hud-secs f1hud-mode-progress';
    box.innerHTML =
      '<div class="f1hud-prog-label">' + esc(label) + '</div>' +
      '<div class="f1hud-prog-bar"><i style="width:' + filled + '%"></i></div>';
    return;
  }

  const subs = hud.subtasks || [];
  // n > 5: gon thanh 4 cot S1 | ... | S{n-1} | S{n}.
  if (n > 5) {
    box.className = 'f1hud-secs f1hud-mode-collapsed';
    const s1 = subs[0] || { state: 'none', i: 1 };
    const mid = subs.slice(1, n - 2); // S2 .. S{n-2}
    const sLast = subs[n - 2] || { state: 'none', i: n - 1 };
    const sEnd = subs[n - 1] || { state: 'none', i: n };
    // Mid: xanh neu all ac/fastest; vang neu co pending/partial; do neu all wrong; bac neu all none.
    let midState = 'none';
    if (mid.length) {
      if (mid.every((s) => s.state === 'ac' || s.state === 'fastest')) midState = 'ac';
      else if (mid.some((s) => s.state === 'pending' || s.state === 'partial')) midState = 'pending';
      else if (mid.every((s) => s.state === 'wrong')) midState = 'wrong';
      else if (mid.every((s) => s.state === 'none')) midState = 'none';
      else midState = 'partial';
    }
    const midTip = mid.map((s) => 'S' + s.i + ': ' + Math.round(s.score) + '/' + Math.round(s.weight)).join('\n');
    box.innerHTML =
      f1SectorHtml('S' + s1.i, s1.state) +
      '<div class="f1hud-sec f1hud-sec-mid" data-state="' + midState + '" title="' + esc(midTip) + '">' +
        '<span>...</span><i style="background:' + (F1_STATE_COLOR[midState] || F1_STATE_COLOR.none) + '"></i>' +
      '</div>' +
      f1SectorHtml('S' + sLast.i, sLast.state) +
      f1SectorHtml('S' + sEnd.i, sEnd.state);
    return;
  }

  // 2 <= n <= 5: n cot deu.
  box.className = 'f1hud-secs f1hud-mode-cols';
  box.innerHTML = subs.map((s) => f1SectorHtml('S' + s.i, s.state)).join('');
}

function f1SectorHtml(label, state) {
  const color = F1_STATE_COLOR[state] || F1_STATE_COLOR.none;
  return '<div class="f1hud-sec" data-state="' + state + '">' +
    '<span>' + esc(label) + '</span><i style="background:' + color + '"></i></div>';
}

/* Cap nhat HUD tu /api/tasks/:id/hud + /api/ranking. */
async function f1Refresh() {
  if (!F1.mounted) return;
  try {
    const rank = await api('/api/ranking');
    if (F1.taskId) {
      const hud = await api('/api/tasks/' + F1.taskId + '/hud');
      f1Apply(hud, rank);
    } else {
      // Chua chon bai: van hien header + so lon, an sector.
      f1Apply({ n: 0, subtasks: [], progress: { done: 0, passed: 0, total: 0 }, frozen: rank && rank.frozen }, rank);
      const secs = document.getElementById('f1hud-secs');
      if (secs) secs.innerHTML = '';
    }
  } catch (e) { /* chua dang nhap -> bo qua */ }
}

function f1Apply(hud, rankBoard) {
  const root = document.getElementById('f1hud');
  if (!root) return;
  root.hidden = false;

  // Ten + hang + logo.
  const nameEl = document.getElementById('f1hud-name');
  const rankEl = document.getElementById('f1hud-rank');
  const logoEl = document.getElementById('f1hud-logo');
  if (nameEl && me) {
    const nm = (me.full_name || me.username || '').toUpperCase();
    nameEl.textContent = nm;
  }
  if (rankEl) {
    rankEl.textContent = hud.rank != null ? ('P' + hud.rank) : '-';
  }
  if (logoEl) {
    if (hud.school_logo) {
      logoEl.src = hud.school_logo;
      logoEl.hidden = false;
    } else {
      logoEl.hidden = true;
    }
  }

  // Khoang cach / FROZEN / leader.
  const gapEl = document.getElementById('f1hud-gap');
  const scoreEl = document.getElementById('f1hud-score');
  const frozen = !!(hud.frozen || (rankBoard && rankBoard.frozen));
  if (gapEl) {
    if (frozen) {
      gapEl.textContent = 'FROZEN';
      gapEl.classList.add('f1hud-frozen');
    } else {
      gapEl.classList.remove('f1hud-frozen');
      if (hud.leader && hud.rank === 1) {
        gapEl.textContent = 'P1 LEADER';
      } else if (hud.gap && hud.gap.to_rank != null) {
        const d = hud.gap.diff;
        gapEl.textContent = (d < 0 ? '' : '+') + d + ' vs P' + hud.gap.to_rank;
      } else if (hud.leader) {
        const d = Math.round((hud.total_score - (hud.leader.total_score || 0)) * 10) / 10;
        gapEl.textContent = 'P1 LEADER';
      } else {
        gapEl.textContent = '';
      }
    }
  }

  // So lon: tong diem; khi dang chấm -> dong ho.
  if (scoreEl) {
    if (hud.pending) {
      scoreEl.classList.add('f1hud-timer');
      f1TickTimer(hud.pending);
    } else {
      scoreEl.classList.remove('f1hud-timer');
      if (F1.timerHandle) { clearInterval(F1.timerHandle); F1.timerHandle = null; }
      scoreEl.textContent = String(Math.round((hud.total_score || 0) * 10) / 10);
    }
  }

  // Sector.
  f1RenderSectors(hud);
}

function f1TickTimer(pending) {
  const scoreEl = document.getElementById('f1hud-score');
  if (!scoreEl) return;
  const since = (pending.since_ts || 0) * 1000;
  const draw = () => {
    const ms = Math.max(0, Date.now() - serverSkew - since);
    scoreEl.textContent = (ms / 1000).toFixed(1) + 's';
  };
  draw();
  if (F1.timerHandle) clearInterval(F1.timerHandle);
  F1.timerHandle = setInterval(draw, 100);
}

/* Mont HUD sau dang nhap. */
function mountF1Hud(user) {
  if (F1.mounted) return;
  F1.mounted = true;
  const root = document.getElementById('f1hud');
  if (!root) return;

  // Chi hien sau khi chon bai (f1SetTask -> f1Refresh -> f1Apply).
  root.hidden = true;

  // Ngon ngu tu select hien tai.
  const langSel = document.getElementById('lang');
  if (langSel) {
    f1SetLang(langSel.value);
    langSel.addEventListener('change', () => f1SetLang(langSel.value));
  }

  // Header -> /ranking.
  const head = document.getElementById('f1hud-head');
  if (head) {
    head.addEventListener('click', (e) => {
      if (e.target && e.target.id === 'f1hud-toggle') return;
      window.open('/ranking', '_blank');
    });
  }

  // Nut thu gon.
  const toggle = document.getElementById('f1hud-toggle');
  if (toggle) {
    toggle.addEventListener('click', (e) => {
      e.stopPropagation();
      F1.collapsed = !F1.collapsed;
      root.classList.toggle('f1hud-collapsed', F1.collapsed);
      toggle.textContent = F1.collapsed ? '+' : '-';
    });
  }

  // Poll nhanh khi dang chấm, cham khi binh thuong.
  const loop = async () => {
    await f1Refresh();
    const delay = (F1.taskId && (document.getElementById('f1hud-score') || {}).classList
      && document.getElementById('f1hud-score').classList.contains('f1hud-timer')) ? 400 : 5000;
    F1.pollHandle = setTimeout(loop, delay);
  };
  loop();
}

/* Goi khi mo bai / chuyen bai. */
function f1SetTask(taskId) {
  F1.taskId = taskId || null;
  if (F1.mounted) f1Refresh();
}

/* Goi khi co su kien WS (submission / ranking). */
function f1OnWsEvent() {
  if (F1.mounted) f1Refresh();
}
