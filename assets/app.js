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
