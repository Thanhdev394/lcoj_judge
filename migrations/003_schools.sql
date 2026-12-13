-- Danh muc Don vi (Truong) + gan don vi cho thi sinh.
-- Idempotent: CREATE IF NOT EXISTS chay moi lan khoi dong server.
-- Cot users.school_id duoc them qua ensure_columns (src/db.rs) de an toan
-- voi tep lcoj.db da co.
CREATE TABLE IF NOT EXISTS schools (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  logo_url TEXT,
  logo_data BLOB,
  logo_mime TEXT,
  created_at TEXT
);
