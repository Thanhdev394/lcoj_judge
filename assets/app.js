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

const VERDICT_TITLES = {
  AC: 'Chính xác hoàn toàn (Accepted)',
  PARTIAL: 'Đạt điểm thành phần (Partial)',
  WA: 'Sai kết quả (Wrong Answer)',
  TLE: 'Quá thời gian chạy (Time Limit Exceeded)',
  MLE: 'Quá giới hạn bộ nhớ (Memory Limit Exceeded)',
  OLE: 'Quá dung lượng xuất (Output Limit Exceeded)',
  RTE: 'Lỗi khi chạy chương trình (Runtime Error)',
  RE: 'Lỗi khi chạy chương trình (Runtime Error)',
  CE: 'Lỗi biên dịch mã nguồn (Compile Error)',
  JE: 'Lỗi bộ chấm bài (Judge Error)',
  SE: 'Lỗi hệ thống (System Error)',
  PENDING: 'Đang chờ chấm...',
  RUNNING: 'Đang chạy bộ test...',
};

function verdictTitle(status) {
  return VERDICT_TITLES[status] || status;
}

function badge(status) {
  const tip = verdictTitle(status);
  return '<span class="badge ' + esc(status) + '" title="' + esc(tip) + '">' + esc(status) + '</span>';
}

/* Giao dien Sang / Toi luu trong localStorage (hoat dong 100% offline). */
function lcojApplyTheme(theme) {
  const t = theme === 'dark' ? 'dark' : 'light';
  document.documentElement.setAttribute('data-theme', t);
  const btn = document.getElementById('themeBtn');
  if (btn) btn.textContent = t === 'dark' ? 'Chế độ Sáng' : 'Chế độ Tối';
  const tvBtn = document.getElementById('tvModeBtn');
  if (tvBtn) tvBtn.textContent = t === 'dark' ? 'Chế độ TV: Tối (bấm để sáng)' : 'Chế độ chiếu TV tối';
}
function lcojInitTheme() {
  try {
    const saved = localStorage.getItem('lcoj_theme');
    if (saved) lcojApplyTheme(saved);
  } catch (e) { /* bo qua */ }
}
function lcojToggleTheme() {
  const cur = document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'light';
  const next = cur === 'dark' ? 'light' : 'dark';
  try { localStorage.setItem('lcoj_theme', next); } catch (e) { /* bo qua */ }
  lcojApplyTheme(next);
}
lcojInitTheme();
if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', lcojInitTheme);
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
  const isAdminPage = role === 'admin';
  box.classList.remove('hidden');
  box.innerHTML =
    '<div class="card loginbox">' +
      '<div class="login-head">' +
        '<img class="login-logo" src="/logo.svg" alt="LCOJ-Judge">' +
        '<h2>' + (isAdminPage ? 'Đăng nhập Giáo viên' : 'Cổng thi LCOJ-Judge') + '</h2>' +
        '<p class="login-sub">' + (isAdminPage ? 'Quản lý đề thi, thí sinh và hệ thống chấm bài' : 'Nhập Số báo danh (SBD) và mật khẩu trên phiếu dự thi') + '</p>' +
      '</div>' +
      '<div class="field"><label for="lg_user">SBD / Tên đăng nhập</label>' +
        '<input id="lg_user" placeholder="' + (isAdminPage ? 'admin' : 'Ví dụ: TS01') + '" autocomplete="username"></div>' +
      '<div class="field"><label for="lg_pass">Mật khẩu</label>' +
        '<input id="lg_pass" type="password" placeholder="Nhập mật khẩu" autocomplete="current-password"></div>' +
      '<button id="lg_btn">Đăng nhập</button>' +
      '<span id="lg_err" class="err"></span>' +
    '</div>';
  const go = async () => {
    const btn = document.getElementById('lg_btn');
    const errEl = document.getElementById('lg_err');
    errEl.textContent = '';
    btn.disabled = true;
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
      errEl.textContent = e.message;
      btn.disabled = false;
    }
  };
  document.getElementById('lg_btn').onclick = go;
  document.getElementById('lg_user').onkeydown = (ev) => { if (ev.key === 'Enter') document.getElementById('lg_pass').focus(); };
  document.getElementById('lg_pass').onkeydown = (ev) => { if (ev.key === 'Enter') go(); };
  setTimeout(() => { const u = document.getElementById('lg_user'); if (u) u.focus(); }, 50);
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
/* F1 Live Telemetry HUD - Antonelli 2026                              */
/* Chi hien khi thi sinh nop bai (PENDING/JUDGING -> ket qua cuoi).    */
/* ------------------------------------------------------------------ */
const F1 = {
  taskId: null,
  subId: null,          // submission dang theo doi
  visible: false,
  closedByUser: false,  // thi sinh da bam x
  timerHandle: null,
  pollHandle: null,
  lang: 'cpp',
  mounted: false,
  admin: false,
};

const F1_STATE_COLOR = {
  fastest: '#a855f7',
  ac: '#22c55e',
  pending: '#eab308',
  partial: '#eab308',
  wrong: '#ef4444',
  none: '#334155',
};

const F1_VERDICT_CLASS = {
  AC: 'f1hud-v-ac',
  PARTIAL: 'f1hud-v-pending',
  WA: 'f1hud-v-wa',
  TLE: 'f1hud-v-tle',
  MLE: 'f1hud-v-mle',
  OLE: 'f1hud-v-mle',
  RE: 'f1hud-v-re',
  RTE: 'f1hud-v-re',
  CE: 'f1hud-v-ce',
  SE: 'f1hud-v-ce',
  JE: 'f1hud-v-ce',
  PENDING: 'f1hud-v-pending',
  JUDGING: 'f1hud-v-pending',
  RUNNING: 'f1hud-v-pending',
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

/* Dinh dang thoi gian chay: 0.0s / 0.3s / 0.04s */
function f1FmtSec(ms) {
  if (!ms || ms <= 0) return '0.0s';
  const s = ms / 1000;
  if (s < 1) return s.toFixed(2) + 's';
  if (s < 10) return s.toFixed(2).replace(/0$/, '') + 's';
  return s.toFixed(1) + 's';
}

/* Ve sector theo che do n. */
function f1RenderSectors(hud) {
  const box = document.getElementById('f1hud-secs');
  if (!box) return;
  const n = hud.n || 0;
  if (n <= 0) { box.innerHTML = ''; return; }

  if (n === 1) {
    const p = hud.progress || { done: 0, passed: 0, total: 0 };
    const total = p.total || 0;
    const filled = total > 0 ? Math.round((p.done / total) * 100) : 0;
    const label = (total > 0 && p.done >= total)
      ? '100%'
      : ('TEST ' + p.done + '/' + total);
    box.className = 'f1hud-secs f1hud-mode-progress';
    box.innerHTML =
      '<div class="f1hud-prog-label">' + esc(label) + '</div>' +
      '<div class="f1hud-prog-bar"><i style="width:' + filled + '%"></i></div>';
    return;
  }

  const subs = hud.subtasks || [];
  if (n > 5) {
    box.className = 'f1hud-secs f1hud-mode-collapsed';
    const s1 = subs[0] || { state: 'none', i: 1 };
    const mid = subs.slice(1, n - 2);
    const sLast = subs[n - 2] || { state: 'none', i: n - 1 };
    const sEnd = subs[n - 1] || { state: 'none', i: n };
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

  box.className = 'f1hud-secs f1hud-mode-cols';
  box.innerHTML = subs.map((s) => f1SectorHtml('S' + s.i, s.state)).join('');
}

function f1SectorHtml(label, state) {
  const color = F1_STATE_COLOR[state] || F1_STATE_COLOR.none;
  return '<div class="f1hud-sec" data-state="' + state + '">' +
    '<span>' + esc(label) + '</span><i style="background:' + color + '"></i></div>';
}

/* Hien HUD khi thi sinh nop bai. */
function f1OnSubmit(subId, task) {
  if (F1.admin || !F1.mounted) return;
  F1.subId = subId || null;
  if (task && task.id) F1.taskId = task.id;
  F1.closedByUser = false;
  F1.visible = true;
  const root = document.getElementById('f1hud');
  if (root) root.hidden = false;
  f1Refresh();
}

/* Nguoi dung bam x. */
function f1Close() {
  F1.visible = false;
  F1.closedByUser = true;
  F1.subId = null;
  const root = document.getElementById('f1hud');
  if (root) root.hidden = true;
  if (F1.timerHandle) { clearInterval(F1.timerHandle); F1.timerHandle = null; }
}

/* Cap nhat HUD: submission + task hud + ranking. */
async function f1Refresh() {
  if (!F1.mounted || F1.admin || !F1.visible || F1.closedByUser) return;
  try {
    let sub = null;
    if (F1.subId) {
      const d = await api('/api/submissions/' + F1.subId);
      sub = d && d.submission ? d.submission : null;
      // Ket qua cuoi -> van giu HUD den khi nguoi dung tat.
      if (sub && sub.task_id && !F1.taskId) F1.taskId = sub.task_id;
    }
    const rank = await api('/api/ranking');
    let hud = null;
    if (F1.taskId) {
      hud = await api('/api/tasks/' + F1.taskId + '/hud');
    }
    f1Apply(hud, rank, sub);
  } catch (e) { /* bo qua */ }
}

function f1Apply(hud, rankBoard, sub) {
  const root = document.getElementById('f1hud');
  if (!root || F1.admin) return;
  if (!F1.visible || F1.closedByUser) { root.hidden = true; return; }
  root.hidden = false;

  // Header: hang / logo / ten / ngon ngu.
  const nameEl = document.getElementById('f1hud-name');
  const rankEl = document.getElementById('f1hud-rank');
  const logoEl = document.getElementById('f1hud-logo');
  if (nameEl && me) {
    nameEl.textContent = (me.full_name || me.username || '').toUpperCase();
  }
  if (rankEl) {
    rankEl.textContent = (hud && hud.rank != null) ? String(hud.rank) : '';
  }
  if (logoEl) {
    if (hud && hud.school_logo) {
      logoEl.src = hud.school_logo;
      logoEl.hidden = false;
    } else {
      logoEl.hidden = true;
    }
  }

  // Dong 1: ma + ten bai.
  const taskEl = document.getElementById('f1hud-task');
  if (taskEl) {
    let label = '';
    if (F1.taskId && typeof tasks !== 'undefined' && tasks) {
      const t = tasks.find((x) => x.id === F1.taskId);
      if (t) label = (t.code ? t.code + ' - ' : '') + (t.title || '');
    }
    taskEl.textContent = label;
    taskEl.title = label;
  }

  // Dong 2: runtime + verdict.
  const rtEl = document.getElementById('f1hud-runtime');
  if (rtEl) {
    if (sub) {
      const st = sub.status;
      const judging = (st === 'PENDING' || st === 'RUNNING' || st === 'QUEUED');
      if (judging) {
        const since = (sub.created_ts || 0) * 1000;
        const label = (st === 'RUNNING') ? 'JUDGING' : 'PENDING';
        const draw = () => {
          const ms = Math.max(0, Date.now() - serverSkew - since);
          rtEl.innerHTML = esc(f1FmtSec(ms)) + '  <span class="f1hud-v-pending">' + label + '</span>';
        };
        draw();
        if (F1.timerHandle) clearInterval(F1.timerHandle);
        F1.timerHandle = setInterval(draw, 100);
      } else {
        if (F1.timerHandle) { clearInterval(F1.timerHandle); F1.timerHandle = null; }
        const vclass = F1_VERDICT_CLASS[st] || '';
        rtEl.innerHTML = esc(f1FmtSec(sub.time_ms)) +
          '  <span class="' + vclass + '">' + esc(st) + '</span>';
      }
    } else {
      if (F1.timerHandle) { clearInterval(F1.timerHandle); F1.timerHandle = null; }
      rtEl.textContent = '';
    }
  }

  // Sector.
  if (hud) f1RenderSectors(hud);
  else {
    const box = document.getElementById('f1hud-secs');
    if (box) box.innerHTML = '';
  }
}

/* Mont HUD - admin khong mont. */
function mountF1Hud(user) {
  if (F1.mounted) return;
  if (user && user.role === 'admin') { F1.admin = true; return; }
  F1.mounted = true;
  const root = document.getElementById('f1hud');
  if (!root) return;
  root.hidden = true; // mac dinh an

  const langSel = document.getElementById('lang');
  if (langSel) {
    f1SetLang(langSel.value);
    langSel.addEventListener('change', () => f1SetLang(langSel.value));
  }

  // Header mo /ranking (tru nut x).
  const head = document.getElementById('f1hud-head');
  if (head) {
    head.addEventListener('click', (e) => {
      if (e.target && e.target.id === 'f1hud-close') return;
      window.open('/ranking', '_blank');
    });
  }

  const closeBtn = document.getElementById('f1hud-close');
  if (closeBtn) {
    closeBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      f1Close();
    });
  }

  // Poll: nhanh khi dang chấm, cham khi co ket qua / an.
  const loop = async () => {
    await f1Refresh();
    let delay = 5000;
    if (F1.visible && !F1.closedByUser) {
      const rt = document.getElementById('f1hud-runtime');
      if (rt && rt.querySelector('.f1hud-v-pending')) delay = 400;
    }
    F1.pollHandle = setTimeout(loop, delay);
  };
  loop();
}

/* Goi khi mo bai / chuyen bai. */
function f1SetTask(taskId) {
  F1.taskId = taskId || null;
}

/* Goi khi co su kien WS. */
function f1OnWsEvent() {
  if (F1.mounted && F1.visible && !F1.closedByUser) f1Refresh();
}
