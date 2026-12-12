-- LCOJ-Judge: luoc do MariaDB / MySQL (utf8mb4). Chay lap lai an toan (IF NOT EXISTS).
-- Moi lenh ket thuc bang dau cham phay o cuoi dong. Khong dat dau cham phay trong chu thich.

CREATE TABLE IF NOT EXISTS contests (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  name VARCHAR(200) NOT NULL,
  start_time DATETIME NULL,
  end_time DATETIME NULL,
  admit_k BIGINT NOT NULL DEFAULT 0,
  logo_url VARCHAR(500) NOT NULL DEFAULT '',
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS users (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  username VARCHAR(64) NOT NULL,
  full_name VARCHAR(200) NOT NULL DEFAULT '',
  class_name VARCHAR(100) NOT NULL DEFAULT '',
  role ENUM('admin','student') NOT NULL DEFAULT 'student',
  salt VARCHAR(32) NOT NULL,
  password_hash CHAR(64) NOT NULL,
  initial_password VARCHAR(64) NOT NULL DEFAULT '',
  plain_ticket_pwd VARCHAR(64) NOT NULL DEFAULT '',
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE KEY uq_users_username (username)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS tasks (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  contest_id BIGINT NOT NULL,
  code VARCHAR(32) NOT NULL,
  title VARCHAR(200) NOT NULL DEFAULT '',
  statement_text MEDIUMTEXT NULL,
  statement_pdf LONGBLOB NULL,
  time_limit_ms BIGINT NOT NULL DEFAULT 1000,
  memory_limit_kb BIGINT NOT NULL DEFAULT 262144,
  max_score DOUBLE NOT NULL DEFAULT 100,
  io_mode ENUM('auto','stdio','file') NOT NULL DEFAULT 'auto',
  input_file VARCHAR(100) NOT NULL DEFAULT '',
  output_file VARCHAR(100) NOT NULL DEFAULT '',
  checker VARCHAR(16) NOT NULL DEFAULT 'token',
  float_eps DOUBLE NOT NULL DEFAULT 0.000001,
  position BIGINT NOT NULL DEFAULT 0,
  reference_lang VARCHAR(16) NOT NULL DEFAULT '',
  reference_code MEDIUMTEXT NULL,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE KEY uq_tasks_code (contest_id, code),
  CONSTRAINT fk_tasks_contest FOREIGN KEY (contest_id) REFERENCES contests(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS testcases (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  task_id BIGINT NOT NULL,
  idx BIGINT NOT NULL,
  group_name ENUM('sample','corner','overflow','stress') NOT NULL DEFAULT 'sample',
  input_data LONGBLOB NOT NULL,
  output_data LONGBLOB NOT NULL,
  weight BIGINT NOT NULL DEFAULT 1,
  UNIQUE KEY uq_testcases_idx (task_id, idx),
  CONSTRAINT fk_testcases_task FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS submissions (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  user_id BIGINT NOT NULL,
  task_id BIGINT NOT NULL,
  language VARCHAR(16) NOT NULL,
  source_code MEDIUMTEXT NOT NULL,
  status VARCHAR(16) NOT NULL DEFAULT 'PENDING',
  score DOUBLE NOT NULL DEFAULT 0,
  compile_log TEXT NULL,
  progress_done BIGINT NOT NULL DEFAULT 0,
  progress_total BIGINT NOT NULL DEFAULT 0,
  time_ms BIGINT NOT NULL DEFAULT 0,
  memory_kb BIGINT NOT NULL DEFAULT 0,
  io_used VARCHAR(8) NOT NULL DEFAULT '',
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  judged_at DATETIME NULL,
  KEY idx_sub_user_task (user_id, task_id),
  KEY idx_sub_status (status),
  CONSTRAINT fk_sub_user FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
  CONSTRAINT fk_sub_task FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS submission_results (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  submission_id BIGINT NOT NULL,
  testcase_id BIGINT NULL,
  idx BIGINT NOT NULL,
  group_name VARCHAR(16) NOT NULL DEFAULT '',
  verdict VARCHAR(16) NOT NULL,
  time_ms BIGINT NOT NULL DEFAULT 0,
  memory_kb BIGINT NOT NULL DEFAULT 0,
  score DOUBLE NOT NULL DEFAULT 0,
  message TEXT NULL,
  KEY idx_res_sub (submission_id),
  CONSTRAINT fk_res_sub FOREIGN KEY (submission_id) REFERENCES submissions(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS proctor_events (
  id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
  user_id BIGINT NOT NULL,
  kind VARCHAR(16) NOT NULL DEFAULT 'alert',
  note VARCHAR(500) NOT NULL DEFAULT '',
  image LONGBLOB NULL,
  image_size BIGINT NOT NULL DEFAULT 0,
  client_ip VARCHAR(64) NOT NULL DEFAULT '',
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  KEY idx_proctor_user (user_id),
  CONSTRAINT fk_proctor_user FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS proctor_status (
  user_id BIGINT NOT NULL PRIMARY KEY,
  hostname VARCHAR(200) NOT NULL DEFAULT '',
  client_ip VARCHAR(64) NOT NULL DEFAULT '',
  last_seen DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  CONSTRAINT fk_pstatus_user FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
