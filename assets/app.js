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
