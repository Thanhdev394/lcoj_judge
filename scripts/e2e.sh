#!/usr/bin/env bash
# Kiem thu E2E toan tuyen qua HTTP API tren server dang chay:
#   Auto Test-Gen (code_chuan.cpp + sample.inp) -> nap Excel thi sinh ->
#   xuat phieu ban PDF -> nop bai stdio va freopen (io_mode=auto) ->
#   kiem tra /api/ranking (solved_first) -> xuat CSV Top K ->
#   gui anh JPEG den /api/proctor/alert.
# Canh bao: chi chay khi lcoj-judge dang lang nghe (xem .github/workflows/ci-lcoj-e2e.yml).
set -euo pipefail

BASE="${LCOJ_BASE:-http://127.0.0.1:8080}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ADMIN_JAR="$(mktemp)"
STUDENT_JAR="$(mktemp)"
WORK="$(mktemp -d)"
trap 'rm -f "$ADMIN_JAR" "$STUDENT_JAR"; rm -rf "$WORK"' EXIT

log() { echo "[e2e] $*"; }
fail() { echo "[e2e] FAIL: $*" >&2; exit 1; }

# doc JSON tu stdin, tinh bieu thuc python co bien d (json da parse).
json_get() {
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"
}

# ---------------------------------------------------------------------------
# 0. Sức khoe dich vu
# ---------------------------------------------------------------------------
health=$(curl -sf "$BASE/api/health") || fail "health check that bai"
case "$health" in
  *'"ok":true'*) ;;
  *) fail "health check that bai: $health" ;;
esac
log "health OK"

# ---------------------------------------------------------------------------
# 1. Dang nhap admin
# ---------------------------------------------------------------------------
curl -sf -c "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"admin123"}' "$BASE/api/login" >/dev/null \
  || fail "dang nhap admin that bai"
log "dang nhap admin (admin/admin123)"

# ---------------------------------------------------------------------------
# 2. Tao bai (io_mode=auto, file SUM.INP/SUM.OUT)
# ---------------------------------------------------------------------------
task_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{
  "code": "SUM",
  "title": "Tong day so",
  "statement_text": "Cho day so a1..an, tinh tong.",
  "io_mode": "auto",
  "input_file": "SUM.INP",
  "output_file": "SUM.OUT",
  "time_limit_ms": 2000,
  "memory_limit_kb": 262144,
  "max_score": 100,
  "checker": "token"
}' "$BASE/api/admin/tasks") || fail "tao bai that bai"
task_id=$(echo "$task_json" | json_get 'd["id"]')
log "da tao bai SUM (id=$task_id, io_mode=auto)"

# ---------------------------------------------------------------------------
# 3. Auto Test-Gen tu code_chuan.cpp + sample.inp
# ---------------------------------------------------------------------------
tg_payload=$(python3 - "$ROOT" <<'PY'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
print(json.dumps({
    "code_chuan": (root / "testdata/code_chuan.cpp").read_text(encoding="utf-8"),
    "language": "cpp",
    "sample_inp": (root / "testdata/sample.inp").read_text(encoding="utf-8"),
    "sample_out": (root / "testdata/sample.out").read_text(encoding="utf-8"),
    "max_n": 1000,
    "max_val": 1000000000,
    "min_val": -1000000,
    "num_tests": 10,
    "structure_hint": "auto",
}))
PY
)
tg=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$tg_payload" "$BASE/api/admin/tasks/$task_id/testgen") || fail "testgen that bai"
shape=$(echo "$tg" | json_get 'd["shape"]')
[ "$shape" = "array" ] || fail "testgen shape=$shape (ky vong array)"
ntests=$(echo "$tg" | json_get 'len(d["tests"])')
[ "$ntests" -ge 5 ] || fail "testgen chi tao $ntests test"
groups=$(echo "$tg" | json_get 'sorted(set(t["group"] for t in d["tests"]))')
for g in sample corner overflow stress; do
  echo "$groups" | grep -qw "$g" || fail "testgen thieu nhom $g"
done
log "testgen OK: shape=$shape, $ntests test, nhom: $groups"

# ---------------------------------------------------------------------------
# 4. Nap Excel thi sinh (SBD/Ho ten/Lop)
# ---------------------------------------------------------------------------
python3 - "$WORK/students.xlsx" <<'PY'
import sys, zipfile
from xml.sax.saxutils import escape

rows = [
    # Hang tieu de.
    [("SBD", "s"), ("Ho ten", "s"), ("Lop", "s")],
    # Du lieu thi sinh.
    [("SV001", "s"), ("Nguyen Van An", "s"), ("10A1", "s")],
    [("SV002", "s"), ("Tran Thi Binh", "s"), ("10A1", "s")],
]

def col_letter(i):
    s = ""
    while True:
        s = chr(ord("A") + i % 26) + s
        i = i // 26 - 1
        if i < 0:
            return s

sheet_rows = []
for ri, row in enumerate(rows, 1):
    cells = []
    for ci, (val, _kind) in enumerate(row):
        ref = f"{col_letter(ci)}{ri}"
        cells.append(f'<c r="{ref}" t="inlineStr"><is><t>{escape(val)}</t></is></c>')
    sheet_rows.append(f'<row r="{ri}">{"".join(cells)}</row>')

sheet = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
    f'<sheetData>{"".join(sheet_rows)}</sheetData></worksheet>'
)
workbook = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
    '<sheets><sheet name="DS" sheetId="1" r:id="rId1"/></sheets></workbook>'
)
wb_rels = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" '
    'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" '
    'Target="worksheets/sheet1.xml"/></Relationships>'
)
root_rels = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" '
    'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
    'Target="xl/workbook.xml"/></Relationships>'
)
content_types = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="xml" ContentType="application/xml"/>'
    '<Override PartName="/xl/workbook.xml" '
    'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
    '<Override PartName="/xl/worksheets/sheet1.xml" '
    'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
    "</Types>"
)
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("[Content_Types].xml", content_types)
    z.writestr("_rels/.rels", root_rels)
    z.writestr("xl/workbook.xml", workbook)
    z.writestr("xl/_rels/workbook.xml.rels", wb_rels)
    z.writestr("xl/worksheets/sheet1.xml", sheet)
PY

imp=$(curl -sf -b "$ADMIN_JAR" \
  -H 'Content-Type: application/vnd.openxmlformats-officedocument.spreadsheetml.sheet' \
  --data-binary "@$WORK/students.xlsx" \
  "$BASE/api/admin/users/import-excel") || fail "nap Excel that bai"
created=$(echo "$imp" | json_get 'd["created"]')
[ "$created" = "2" ] || fail "nap Excel: created=$created (ky vong 2)"
stu_user=$(echo "$imp" | json_get 'd["accounts"][0]["username"]')
stu_pass=$(echo "$imp" | json_get 'd["accounts"][0]["password"]')
[ "$stu_user" = "SV001" ] || fail "SBD khong dung: $stu_user"
log "nap Excel OK: SV001/SV002, mat khau tu sinh"

# ---------------------------------------------------------------------------
# 5. Cot plain_ticket_pwd (xem truc tiep tren DB Browser for SQLite)
# ---------------------------------------------------------------------------
users=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users") || fail "danh sach user that bai"
plain=$(echo "$users" | json_get "[u['plain_ticket_pwd'] for u in d['users'] if u['username']=='SV001'][0]")
[ "$plain" = "$stu_pass" ] || fail "plain_ticket_pwd='$plain' khop mat khau '$stu_pass'"
log "plain_ticket_pwd OK: cot luu mat khau goc dung"

# ---------------------------------------------------------------------------
# 6. Xuat phieu ban PDF (phong chu tich hop, ten bo dau)
# ---------------------------------------------------------------------------
curl -sf -b "$ADMIN_JAR" -o "$WORK/tickets.pdf" "$BASE/api/admin/tickets.pdf" \
  || fail "xuat PDF that bai"
head -c 4 "$WORK/tickets.pdf" | grep -q '%PDF' || fail "tep ket qua khong phai PDF"
pdf_size=$(wc -c < "$WORK/tickets.pdf")
[ "$pdf_size" -gt 1000 ] || fail "PDF qua nho ($pdf_size byte)"
log "xuat PDF OK: $pdf_size byte"

# ---------------------------------------------------------------------------
# 7. Dang nhap thi sinh
# ---------------------------------------------------------------------------
curl -sf -c "$STUDENT_JAR" -H 'Content-Type: application/json' \
  -d "{\"username\":\"$stu_user\",\"password\":\"$stu_pass\"}" "$BASE/api/login" >/dev/null \
  || fail "dang nhap thi sinh that bai"
log "dang nhap thi sinh $stu_user"

# ---------------------------------------------------------------------------
# 8. Nop bai: stdio truoc, sau do freopen (ca hai voi io_mode=auto)
# ---------------------------------------------------------------------------
submit_one() {
  local file="$1" label="$2" payload sub
  payload=$(python3 -c '
import json, pathlib, sys
print(json.dumps({"task_id": int(sys.argv[1]), "language": "cpp",
                  "code": pathlib.Path(sys.argv[2]).read_text(encoding="utf-8")}))' \
    "$task_id" "$file")
  sub=$(curl -sf -b "$STUDENT_JAR" -H 'Content-Type: application/json' \
    -d "$payload" "$BASE/api/submit") || fail "$label: nop bai that bai"
  echo "$sub" | json_get 'd["id"]'
}

wait_verdict() {
  local id="$1" label="$2" st="" i
  for i in $(seq 1 180); do
    st=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$task_id" |
      python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$id")
    case "$st" in
      PENDING | RUNNING) sleep 1 ;;
      *)
        echo "$st"
        return 0
        ;;
    esac
  done
  fail "$label: cham bai qua 180 giay (id=$id)"
}

io_used_of() {
  local id="$1"
  curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$task_id" |
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["io_used"] for s in d if s["id"]==int(sys.argv[1])))' "$id"
}

sub_stdio_id=$(submit_one "$ROOT/testdata/sum_stdio.cpp" "stdio")
v=$(wait_verdict "$sub_stdio_id" "stdio")
[ "$v" = "AC" ] || fail "bai stdio: verdict=$v (ky vong AC)"
io1=$(io_used_of "$sub_stdio_id")
[ "$io1" = "stdio" ] || fail "bai stdio: io_used=$io1 (ky vong stdio)"
log "nop bai stdio OK: verdict=AC, io_used=stdio"

sub_file_id=$(submit_one "$ROOT/testdata/sum_freopen.cpp" "freopen")
v=$(wait_verdict "$sub_file_id" "freopen")
[ "$v" = "AC" ] || fail "bai freopen: verdict=$v (ky vong AC)"
io2=$(io_used_of "$sub_file_id")
[ "$io2" = "file" ] || fail "bai freopen: io_used=$io2 (ky vong file)"
log "nop bai freopen OK: verdict=AC, io_used=file (auto phat hien file IO)"

# ---------------------------------------------------------------------------
# 9. /api/ranking: solved_first (first solver) da duoc cap nhat
# ---------------------------------------------------------------------------
board=$(curl -sf "$BASE/api/ranking") || fail "lay bang diem that bai"
echo "$board" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["tasks"] and d["tasks"][0]["code"] == "SUM", d["tasks"]
row = next((r for r in d["rows"] if r["username"] == "SV001"), None)
assert row is not None, "SV001 khong co tren bang diem"
cell = row["cells"][0]
assert cell["state"] == "ac", cell
assert cell["first"] is True, "solved_first chua duoc danh dau: %r" % cell
assert cell["score"] > 0, cell
print("ranking: state=ac solved_first=True score=%.2f" % cell["score"])
' || fail "kiem tra /api/ranking that bai"
log "/api/ranking OK: solved_first da cap nhat"

# ---------------------------------------------------------------------------
# 10. Xuat CSV Top K (BOM UTF-8 + danh dau TOP)
# ---------------------------------------------------------------------------
curl -sf -b "$ADMIN_JAR" -o "$WORK/scores.csv" "$BASE/api/admin/export.csv?k=1" \
  || fail "xuat CSV that bai"
python3 - "$WORK/scores.csv" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
assert data[:3] == b"\xef\xbb\xbf", "thieu BOM UTF-8"
text = data.decode("utf-8-sig")
lines = text.splitlines()
assert lines and lines[0].startswith("Rank,SBD,Ho ten,Lop"), lines[0] if lines else ""
assert "SV001" in text, "thieu SV001"
assert "TOP 1" in text, "thieu danh dau TOP 1"
print("csv: BOM OK, TOP 1 OK")
PY
log "xuat CSV Top K OK"

# ---------------------------------------------------------------------------
# 11. Gui anh JPEG den /api/proctor/alert (kiem tra qua admin)
# ---------------------------------------------------------------------------
curl -sf -b "$STUDENT_JAR" -H 'Content-Type: application/json' \
  -d '{"hostname":"ci-e2e"}' "$BASE/api/proctor/heartbeat" >/dev/null \
  || fail "proctor heartbeat that bai"

python3 - "$WORK/alert.jpg" <<'PY'
import base64, sys
# Anh JPEG 1x1 toi thieu (bat dau bang FF D8) dung de kiem tra dinh dang.
b = base64.b64decode(
    "/9j/4AAQSkZJRgABAQEAYABgAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0a"
    "HBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIy"
    "MjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAABAAEDASIA"
    "AhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQA"
    "AAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3"
    "ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWm"
    "p6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEA"
    "AwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSEx"
    "BhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElK"
    "U1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3"
    "uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD3+iiig"
    "D//2Q=="
)
assert b[:2] == b"\xff\xd8", "JPEG khong bat dau bang FF D8"
open(sys.argv[1], "wb").write(b)
PY

curl -sf -b "$STUDENT_JAR" --data-binary "@$WORK/alert.jpg" \
  "$BASE/api/proctor/alert?note=e2e-test" >/dev/null \
  || fail "gui proctor alert that bai"

events=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/proctor/events") \
  || fail "doc proctor events that bai"
echo "$events" | python3 -c '
import json, sys
evs = json.load(sys.stdin)
assert isinstance(evs, list) and evs, evs
hit = [e for e in evs if e["kind"] == "alert" and e["note"] == "e2e-test"]
assert hit, evs
assert hit[0]["image_size"] > 0, "anh khong duoc luu"
print("proctor: alert da nhan, anh %d byte" % hit[0]["image_size"])
' || fail "xac nhan proctor alert that bai"
log "proctor alert OK: nhan anh JPEG, luu thanh cong"

log "TOAN BO E2E PASS"
