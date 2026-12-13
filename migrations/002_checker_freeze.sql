-- Custom Checker C++ (testlib) + Scoreboard Freeze/Unfreeze chuan ICPC.
-- Danh cho tep lcoj.db cu: ALTER TABLE an toan, khong pha du lieu.
-- Luu y: server tu dong them cac cot nay qua ensure_columns (src/db.rs) khi
-- khoi dong; file nay chi danh cho tham khau hoac chay thu cong bang sqlite3.

ALTER TABLE tasks ADD COLUMN checker_code TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN checker_lang TEXT DEFAULT 'diff';

ALTER TABLE contests ADD COLUMN freeze_minutes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE contests ADD COLUMN is_frozen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE contests ADD COLUMN freeze_at INTEGER;
