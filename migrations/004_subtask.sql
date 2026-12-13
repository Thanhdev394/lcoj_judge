-- Ho tro Subtask: chấm gom nhóm theo Subtask (IOI/VOI/HSG).
-- Cot moi duoc them an toan qua ensure_columns (src/db.rs) de giu nguon lcoj.db cu:
--   tasks.scoring_mode     TEXT NOT NULL DEFAULT 'test'   ('test' | 'subtask')
--   testcases.subtask      INTEGER NOT NULL DEFAULT 1
--   testcases.subtask_weight REAL NOT NULL DEFAULT 0       (tong = 100.0)
-- Chi tao index idempotent o day (moi lan khoi dong server).
CREATE INDEX IF NOT EXISTS idx_testcases_subtask ON testcases(task_id, subtask);
