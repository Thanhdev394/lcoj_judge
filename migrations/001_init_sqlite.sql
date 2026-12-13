-- LCOJ-Judge: luoc do SQLite (tep lcoj.db nhung trong binary, zero-installation).
-- Chay lap lai an toan (IF NOT EXISTS). Moi lenh ket thuc bang dau cham phay.
-- Thoi gian luu dang so nguyen epoch giay (unix). PRAGMA WAL chiu tai nhieu
-- thi sinh nop bai cung luc; busy_timeout duoc thiet lap moi ket noi trong db.rs.

PRAGMA journal_mode = WAL;

CREATE TABLE IF NOT EXISTS contests (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  start_time INTEGER,
  end_time INTEGER,
  admit_k INTEGER NOT NULL DEFAULT 0,
  logo_url TEXT NOT NULL DEFAULT '',
  enable_webcam INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);

CREATE TABLE IF NOT EXISTS users (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  username TEXT NOT NULL,
  full_name TEXT NOT NULL DEFAULT '',
  class_name TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL DEFAULT 'student' CHECK (role IN ('admin','student')),
  salt TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  initial_password TEXT NOT NULL DEFAULT '',
  plain_ticket_pwd TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
  UNIQUE (username)
);

CREATE TABLE IF NOT EXISTS tasks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  contest_id INTEGER NOT NULL REFERENCES contests(id) ON DELETE CASCADE,
  code TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  statement_text TEXT,
  statement_pdf BLOB,
  input_spec TEXT,
  output_spec TEXT,
  note_text TEXT,
  sample_input TEXT,
  sample_output TEXT,
  time_limit_ms INTEGER NOT NULL DEFAULT 1000,
  memory_limit_kb INTEGER NOT NULL DEFAULT 262144,
  max_score REAL NOT NULL DEFAULT 100,
  io_mode TEXT NOT NULL DEFAULT 'auto' CHECK (io_mode IN ('auto','stdio','file')),
  input_file TEXT NOT NULL DEFAULT '',
  output_file TEXT NOT NULL DEFAULT '',
  checker TEXT NOT NULL DEFAULT 'token' CHECK (checker IN ('token','float')),
  float_eps REAL NOT NULL DEFAULT 0.000001,
  position INTEGER NOT NULL DEFAULT 0,
  reference_lang TEXT NOT NULL DEFAULT '',
  reference_code TEXT,
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
  UNIQUE (contest_id, code)
);

-- De bai dinh kem nhieu trang: PDF (1 trang application/pdf) hoac nhieu anh
-- (image/png|jpeg|webp theo thu tu trang). page_no bat dau tu 0.
CREATE TABLE IF NOT EXISTS task_statement_pages (
  task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  page_no INTEGER NOT NULL,
  content_type TEXT NOT NULL,
  data BLOB NOT NULL,
  PRIMARY KEY (task_id, page_no)
);

CREATE TABLE IF NOT EXISTS testcases (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  group_name TEXT NOT NULL DEFAULT 'sample' CHECK (group_name IN ('sample','corner','overflow','stress')),
  input_data BLOB NOT NULL,
  output_data BLOB NOT NULL,
  weight INTEGER NOT NULL DEFAULT 1,
  UNIQUE (task_id, idx)
);

CREATE TABLE IF NOT EXISTS submissions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  language TEXT NOT NULL,
  source_code TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'PENDING',
  score REAL NOT NULL DEFAULT 0,
  progress_done INTEGER NOT NULL DEFAULT 0,
  progress_total INTEGER NOT NULL DEFAULT 0,
  time_ms INTEGER NOT NULL DEFAULT 0,
  memory_kb INTEGER NOT NULL DEFAULT 0,
  io_used TEXT NOT NULL DEFAULT '',
  compile_log TEXT,
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
  judged_at INTEGER
);

CREATE TABLE IF NOT EXISTS submission_results (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  submission_id INTEGER NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
  testcase_id INTEGER NOT NULL,
  idx INTEGER NOT NULL,
  group_name TEXT NOT NULL DEFAULT 'sample',
  verdict TEXT NOT NULL,
  time_ms INTEGER NOT NULL DEFAULT 0,
  memory_kb INTEGER NOT NULL DEFAULT 0,
  score REAL NOT NULL DEFAULT 0,
  message TEXT
);

CREATE TABLE IF NOT EXISTS proctor_status (
  user_id INTEGER PRIMARY KEY,
  hostname TEXT NOT NULL DEFAULT '',
  client_ip TEXT NOT NULL DEFAULT '',
  last_seen INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);

CREATE TABLE IF NOT EXISTS proctor_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind TEXT NOT NULL DEFAULT 'alert',
  note TEXT NOT NULL DEFAULT '',
  image BLOB,
  image_size INTEGER NOT NULL DEFAULT 0,
  client_ip TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);

CREATE INDEX IF NOT EXISTS idx_submissions_user ON submissions(user_id);
CREATE INDEX IF NOT EXISTS idx_submissions_task ON submissions(task_id);
CREATE INDEX IF NOT EXISTS idx_testcases_task ON testcases(task_id);
CREATE INDEX IF NOT EXISTS idx_results_submission ON submission_results(submission_id);
CREATE INDEX IF NOT EXISTS idx_events_user ON proctor_events(user_id);
