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
fail() {
  local where="${BASH_SOURCE[1]:-?}:${BASH_LINENO[0]:-?}"
  echo "[e2e] FAIL ($where): $*" >&2
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::error::E2E FAIL ($where): $*"; fi
  exit 1
}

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
# 0b. Phien ban build (/api/version: version, git_hash, build_date)
# ---------------------------------------------------------------------------
ver=$(curl -sf "$BASE/api/version") || fail "/api/version that bai"
echo "$ver" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d.get("version"), d
assert d.get("git_hash"), d
assert len(d.get("build_date", "")) == 10 and d["build_date"][4] == "-", d
print("version %s (%s - %s)" % (d["version"], d["git_hash"], d["build_date"]))
' || fail "version fields khong day du: $ver"
log "/api/version OK: $ver"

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
}' "$BASE/api/admin/tasks") || fail "tao bai that bai: $(curl -s -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{"code":"SUM","title":"x"}' "$BASE/api/admin/tasks" | head -c 300)"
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

# ---------------------------------------------------------------------------
# 12. Cong tac webcam tren ky thi (enable_webcam, mac dinh TAT)
# ---------------------------------------------------------------------------
contest_json=$(curl -sf "$BASE/api/contest") || fail "lay ky thi that bai"
cid_e2e=$(echo "$contest_json" | json_get 'd["contest"]["id"]')
webcam=$(echo "$contest_json" | json_get 'd["contest"]["enable_webcam"]')
[ "$webcam" = "0" ] || [ "$webcam" = "1" ] || fail "enable_webcam khong co: $webcam"
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"id\": $cid_e2e, \"name\": \"Ky thi mac dinh\", \"enable_webcam\": 1}" \
  "$BASE/api/admin/contests" >/dev/null || fail "bat webcam that bai"
w2=$(curl -sf "$BASE/api/contest?contest_id=$cid_e2e" | json_get 'd["contest"]["enable_webcam"]')
[ "$w2" = "1" ] || fail "enable_webcam van $w2 sau khi bat"
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"id\": $cid_e2e, \"name\": \"Ky thi mac dinh\", \"enable_webcam\": 0}" \
  "$BASE/api/admin/contests" >/dev/null || fail "tat webcam that bai"
w3=$(curl -sf "$BASE/api/contest?contest_id=$cid_e2e" | json_get 'd["contest"]["enable_webcam"]')
[ "$w3" = "0" ] || fail "enable_webcam van $w3 sau khi tat"
log "enable_webcam OK: bat/tat duoc, mac dinh TAT"

# ---------------------------------------------------------------------------
# 13. De bai dinh kem PDF (upload JSON base64 + doc lai + xoa)
# ---------------------------------------------------------------------------
pdf_b64=$(python3 -c '
import base64
pdf = (b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n"
       b"2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n"
       b"3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\n"
       b"xref\n0 4\ntrailer<</Size 4/Root 1 0 R>>\n%%EOF\n")
print(base64.b64encode(pdf).decode())')
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"pages\": [{\"content_type\": \"application/pdf\", \"data_base64\": \"$pdf_b64\"}]}" \
  "$BASE/api/admin/tasks/$task_id/statement" >/dev/null || fail "upload de PDF that bai"
stmt_code=$(curl -s -b "$ADMIN_JAR" -o "$WORK/stmt.pdf" -w '%{http_code}' "$BASE/api/tasks/$task_id/statement")
[ "$stmt_code" = "200" ] || fail "doc de PDF: HTTP $stmt_code"
head -c 4 "$WORK/stmt.pdf" | grep -q '%PDF' || fail "khong doc duoc noi dung PDF"
curl -sf -b "$ADMIN_JAR" -X DELETE "$BASE/api/admin/tasks/$task_id/statement" >/dev/null \
  || fail "xoa de dinh kem that bai"
stmt_code2=$(curl -s -b "$ADMIN_JAR" -o /dev/null -w '%{http_code}' "$BASE/api/tasks/$task_id/statement")
[ "$stmt_code2" = "404" ] || fail "sau khi xoa de van tra HTTP $stmt_code2"
log "upload/xoa de PDF OK"

# ---------------------------------------------------------------------------
# 14. Tai bo test (zip Themis + nhieu tep phang) + them/xoa test le
# ---------------------------------------------------------------------------
upt_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{
  "code": "UPTEST", "title": "Bai tai test", "io_mode": "stdio",
  "time_limit_ms": 1000, "memory_limit_kb": 262144, "max_score": 100, "checker": "token"
}' "$BASE/api/admin/tasks") || fail "tao bai UPTEST that bai"
upt_id=$(echo "$upt_json" | json_get 'd["id"]')

python3 - "$WORK/tests.zip" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("Tasks/UPTEST/Test01/UPTEST.INP", "1\n")
    z.writestr("Tasks/UPTEST/Test01/UPTEST.OUT", "1\n")
    z.writestr("Tasks/UPTEST/Test02/UPTEST.INP", "1 2 3\n")
    z.writestr("Tasks/UPTEST/Test02/UPTEST.OUT", "6\n")
    z.writestr("README.md", "bo test mau")
PY
up_b64=$(base64 -w0 "$WORK/tests.zip" 2>/dev/null || base64 "$WORK/tests.zip" | tr -d '\n')
up_raw=$(curl -s -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"zip_base64\": \"$up_b64\"}" -w '\n%{http_code}' \
  "$BASE/api/admin/tasks/$upt_id/testcases/upload") || fail "tai zip test: khong ket noi duoc"
up_code=$(echo "$up_raw" | tail -n1)
up=$(echo "$up_raw" | sed '$d')
[ "$up_code" = "200" ] || fail "tai zip test: HTTP $up_code - $up"
n_imp=$(echo "$up" | json_get 'd["imported"]')
[ "$n_imp" = "2" ] || fail "zip: imported=$n_imp (ky vong 2)"
tcs=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tasks/$upt_id/testcases") || fail "danh sach test that bai"
n_tc=$(echo "$tcs" | python3 -c 'import json,sys; print(len(json.load(sys.stdin)))')
[ "$n_tc" = "2" ] || fail "sau zip co $n_tc test"
grp=$(echo "$tcs" | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["group_name"])')
[ "$grp" = "sample" ] || fail "cap dau tien phai la sample, co $grp"

f_b64=$(printf '7\n' | base64 -w0)
up2=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"files\": [{\"name\": \"01.inp\", \"data_base64\": \"$f_b64\"}, {\"name\": \"01.out\", \"data_base64\": \"$f_b64\"}]}" \
  "$BASE/api/admin/tasks/$upt_id/testcases/upload") || fail "tai nhieu tep that bai"
n2=$(echo "$up2" | json_get 'd["imported"]')
[ "$n2" = "1" ] || fail "nhieu tep: imported=$n2 (ky vong 1)"

man=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"group": "corner", "input": "42\n", "output": "42\n"}' \
  "$BASE/api/admin/tasks/$upt_id/testcases/manual") || fail "them test le that bai"
tc_id=$(echo "$man" | json_get 'd["id"]')
prev=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/testcases/$tc_id/data?kind=input")
[ "$prev" = "42" ] || fail "xem truoc input = '$prev' (ky vong 42)"
curl -sf -b "$ADMIN_JAR" -X DELETE "$BASE/api/admin/testcases/$tc_id" >/dev/null \
  || fail "xoa test le that bai"
n_tc2=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tasks/$upt_id/testcases" | \
  python3 -c 'import json,sys; print(len(json.load(sys.stdin)))')
[ "$n_tc2" = "3" ] || fail "sau xoa le co $n_tc2 test (ky vong 3)"
log "quan ly test OK: zip Themis, nhieu tep, them/xoa le, xem truoc"

# ---------------------------------------------------------------------------
# 15. Testgen: so test le (1) va cau truc empty / single / line
# ---------------------------------------------------------------------------
gen_one() {
  local code="$1" sample_in="$2" sample_out="$3" hint="$4" num="$5" expect_shape="$6" expect_n="$7"
  local payload tg shape n
  payload=$(python3 -c '
import json, sys
print(json.dumps({
    "code_chuan": sys.argv[1], "language": "python",
    "sample_inp": sys.argv[2], "sample_out": sys.argv[3],
    "max_n": 100, "max_val": 1000000000, "min_val": None,
    "num_tests": int(sys.argv[4]), "structure_hint": sys.argv[5],
}))' "$code" "$sample_in" "$sample_out" "$num" "$hint")
  tg=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
    -d "$payload" "$BASE/api/admin/tasks/$upt_id/testgen") || fail "testgen ($expect_shape) that bai"
  shape=$(echo "$tg" | json_get 'd["shape"]')
  [ "$shape" = "$expect_shape" ] || fail "testgen shape=$shape (ky vong $expect_shape)"
  n=$(echo "$tg" | json_get 'len(d["tests"])')
  [ "$n" = "$expect_n" ] || fail "testgen $expect_shape: $n test (ky vong $expect_n)"
  log "testgen $expect_shape OK: num_tests=$num -> $n test"
}

gen_one 'print("Hello World!")' '' 'Hello World!
' 'empty' 1 'empty' 1

gen_one 'n = int(input()); print(n * 2)' '5
' '10
' 'auto' 3 'single' 3

gen_one 'print(sum(map(int, input().split())))' '1 2 3
' '6
' 'auto' 4 'line' 4

# ---------------------------------------------------------------------------
# 15b. Testgen Xau ky tu: sample khong phai so, max_val null, 2 subtask (1000 / 200000)
# ---------------------------------------------------------------------------
str_payload=$(python3 - <<'PYEOF'
import json
code = """
#include <iostream>
#include <cstdio>
#include <cctype>
#include <string>
#include <vector>
#include <algorithm>
using namespace std;
int main(){
  string s;
  getline(cin, s);
  vector<string> w; string cur;
  for (char c : s) {
    if (isspace((unsigned char)c)) { if (!cur.empty()) { w.push_back(cur); cur.clear(); } }
    else cur.push_back(c);
  }
  if (!cur.empty()) w.push_back(cur);
  for (size_t i = 0; i < w.size(); i++) {
    string r = w[i]; reverse(r.begin(), r.end());
    bool pal = true;
    for (size_t k = 0; k < w[i].size(); k++)
      if (tolower((unsigned char)w[i][k]) != tolower((unsigned char)r[k])) { pal = false; break; }
    if (pal) for (char &ch : r) ch = (char)toupper((unsigned char)ch);
    if (i) putchar('-');
    fputs(r.c_str(), stdout);
  }
  putchar('\\n');
  return 0;
}
"""
print(json.dumps({
    "code_chuan": code,
    "language": "cpp",
    "sample_inp": "  Lao cai  LcL  ",
    "sample_out": "oaL-iac-LCL",
    "max_n": 1000,
    "max_val": None,
    "min_val": None,
    "num_tests": 8,
    "structure_hint": "auto",
    "subtasks": [
        {"num_tests": 6, "weight": 50, "max_n": 1000, "min_val": None, "max_val": None, "special": "general"},
        {"num_tests": 6, "weight": 50, "max_n": 200000, "min_val": None, "max_val": None, "special": "general"},
    ],
}))
PYEOF
)
str=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$str_payload" "$BASE/api/admin/tasks/$upt_id/testgen") || fail "testgen xau that bai"
str_shape=$(echo "$str" | json_get 'd["shape"]')
case "$str_shape" in
  string_line|string_token|string_lines) ;;
  *) fail "testgen xau shape=$str_shape (ky vong string_*)" ;;
esac
str_n=$(echo "$str" | json_get 'len(d["tests"])')
[ "$str_n" -ge 8 ] || fail "testgen xau chi tao $str_n test"
str_max=$(echo "$str" | json_get 'max(t["input_bytes"] for t in d["tests"])')
python3 -c "import sys; n=int(sys.argv[1]); assert 200000 <= n <= 200016, n" "$str_max" \
  || fail "test xau lon nhat=$str_max (ky vong ~200000)"
int_null=$(python3 -c '
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
print(json.dumps({
    "code_chuan": (root / "testdata/code_chuan.cpp").read_text(encoding="utf-8"),
    "language": "cpp",
    "sample_inp": (root / "testdata/sample.inp").read_text(encoding="utf-8"),
    "sample_out": (root / "testdata/sample.out").read_text(encoding="utf-8"),
    "max_n": 100, "max_val": None, "min_val": None,
    "num_tests": 5, "structure_hint": "auto",
}))' "$ROOT")
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$int_null" "$BASE/api/admin/tasks/$upt_id/testgen" >/dev/null \
  || fail "testgen so max_val null that bai"
log "testgen xau OK: shape=$str_shape, $str_n test, max_bytes=$str_max; so max_val null OK"

# ---------------------------------------------------------------------------
# 16. Dong bo 2 chieu sample_input / sample_output voi tab Tu sinh test
# ---------------------------------------------------------------------------
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"id\": $upt_id, \"sample_input\": \"1 2 3\", \"sample_output\": \"6\"}" \
  "$BASE/api/admin/tasks" >/dev/null || fail "luu sample that bai"
si=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tasks?contest_id=$cid_e2e" | python3 -c '
import json, sys
d = json.load(sys.stdin)
t = next(x for x in d["tasks"] if x["id"] == int(sys.argv[1]))
print(t.get("sample_input") or "")' "$upt_id")
[ "$si" = "1 2 3" ] || fail "sample_input khong dong bo: '$si'"
log "dong bo sample_input/sample_output OK"

# ---------------------------------------------------------------------------
# 17. May cham (Judge): status, judge_workers, selftest A+B
# ---------------------------------------------------------------------------
jst=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/judge/status") || fail "judge status that bai"
echo "$jst" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["tools"]["gpp"]["path"], d["tools"]
assert d["tools"]["python"]["path"], d["tools"]
assert d["sandbox"], d
assert d["testlib"]["embedded"] is True and d["testlib"]["bytes"] > 1000, d["testlib"]
assert d["temp_writable"] is True, d
for key in ("workers", "running", "pending", "judged_total", "avg_ms"):
    assert key in d["queue"], d["queue"]
for key in ("os", "cpu_cores", "uptime_sec"):
    assert key in d["system"], d["system"]
assert d["build"]["version"], d["build"]
assert isinstance(d["lan_ips"], list), d
assert d["port"], d
print("judge status: workers=%s judged=%s os=%s" % (d["queue"]["workers"], d["queue"]["judged_total"], d["system"]["os"]))
' || fail "judge status khong day du"
log "judge status OK"

jw=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"workers": 2}' "$BASE/api/admin/judge/workers") || fail "dat judge_workers that bai"
echo "$jw" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["workers"]==2, d' \
  || fail "judge_workers khong nhan: $jw"
jw=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"workers": 1}' "$BASE/api/admin/judge/workers") || fail "dat lai judge_workers that bai"
log "judge_workers chinh tai cho OK (1 -> 2 -> 1)"

jst2=$(curl -sf -b "$ADMIN_JAR" -X POST "$BASE/api/admin/judge/selftest") || fail "selftest that bai"
echo "$jst2" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["ok"] is True, d
for lang in ("cpp", "python"):
    r = d[lang]
    assert r["ok"] is True, (lang, r)
    assert r["compile_ms"] >= 0 and r["run_ms"] >= 0, r
    assert r["verdict"] == "OK", (lang, r)
print("selftest: cpp %s ms run %s ms; python %s ms run %s ms" % (
    d["cpp"]["compile_ms"], d["cpp"]["run_ms"], d["python"]["compile_ms"], d["python"]["run_ms"]))
' || fail "selftest khong dat"
log "judge selftest OK: C++17 + Python 3 dat qua pipeline sandbox"

# ---------------------------------------------------------------------------
# 18. Custom Checker C++ (testlib.h): hoan vi - AC va WA
# ---------------------------------------------------------------------------
perm_code=$(cat <<'CHK'
#include "testlib.h"
#include <vector>
int main(int argc, char** argv) {
    registerTestlibCmd(argc, argv);
    int n = ans.readInt();
    std::vector<int> want(n);
    for (int i = 0; i < n; i++) want[i] = ans.readInt();
    int m = ouf.readInt();
    ensuref(m == n, "expected n=%d, got n=%d", n, m);
    for (int i = 0; i < n; i++) {
        int got = ouf.readInt();
        ensuref(got == want[i], "position %d: expected %d, got %d", i + 1, want[i], got);
    }
    quitp(1.0);
}
CHK
)
perm_payload=$(python3 -c '
import json, sys
print(json.dumps({
    "code": "PERM", "title": "Hoan vi day so", "io_mode": "stdio",
    "input_file": "PERM.INP", "output_file": "PERM.OUT",
    "time_limit_ms": 2000, "memory_limit_kb": 262144, "max_score": 100,
    "checker": "token", "checker_mode": "cpp", "checker_code": sys.argv[1],
}))' "$perm_code")
perm_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$perm_payload" "$BASE/api/admin/tasks") || fail "tao bai PERM that bai"
perm_id=$(echo "$perm_json" | json_get 'd["id"]')

curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{
  "group": "sample",
  "input": "5\n1 2 3 4 5\n",
  "output": "1 2 3 4 5\n"
}' "$BASE/api/admin/tasks/$perm_id/testcases/manual" >/dev/null \
  || fail "them test PERM that bai"

submit_t() {
  local tid="$1" file="$2" label="$3" payload sub
  payload=$(python3 -c '
import json, pathlib, sys
print(json.dumps({"task_id": int(sys.argv[1]), "language": "cpp",
                  "code": pathlib.Path(sys.argv[2]).read_text(encoding="utf-8")}))' \
    "$tid" "$file")
  sub=$(curl -sf -b "$STUDENT_JAR" -H 'Content-Type: application/json' \
    -d "$payload" "$BASE/api/submit") || fail "$label: nop bai that bai"
  echo "$sub" | json_get 'd["id"]'
}

wait_verdict_t() {
  local tid="$1" sid="$2" label="$3" st="" i
  for i in $(seq 1 180); do
    st=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$tid" |
      python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$sid")
    case "$st" in
      PENDING | RUNNING) sleep 1 ;;
      *) echo "$st"; return 0 ;;
    esac
  done
  fail "$label: cham bai qua 180 giay (id=$sid)"
}

cat > "$WORK/perm_ok.cpp" <<'CPP'
#include <cstdio>
int main() {
    int n; if (scanf("%d", &n) != 1) return 0;
    for (int i = 0; i < n; i++) { int x; scanf("%d", &x); printf("%d ", x); }
    puts("");
    return 0;
}
CPP
cat > "$WORK/perm_bad.cpp" <<'CPP'
#include <cstdio>
int main() {
    int n; if (scanf("%d", &n) != 1) return 0;
    int a[1000];
    for (int i = 0; i < n; i++) scanf("%d", &a[i]);
    for (int i = n - 1; i >= 0; i--) printf("%d ", a[i]);
    puts("");
    return 0;
}
CPP

pid_ok=$(submit_t "$perm_id" "$WORK/perm_ok.cpp" "perm AC")
v=$(wait_verdict_t "$perm_id" "$pid_ok" "perm AC")
[ "$v" = "AC" ] || fail "custom checker: bai dung verdict=$v (ky vong AC)"
pid_bad=$(submit_t "$perm_id" "$WORK/perm_bad.cpp" "perm WA")
v=$(wait_verdict_t "$perm_id" "$pid_bad" "perm WA")
[ "$v" = "WA" ] || fail "custom checker: bai sai verdict=$v (ky vong WA)"
log "custom checker testlib OK: hoan vi AC + WA (checker.exe chay moi test)"

# ---------------------------------------------------------------------------
# 19. OLE: in vuot 64 MB -> verdict OLE (khong nap vao RAM)
# ---------------------------------------------------------------------------
ole_payload=$(python3 -c 'print(__import__("json").dumps({
    "code": "OLE", "title": "Qua gioi han output", "io_mode": "stdio",
    "input_file": "OLE.INP", "output_file": "OLE.OUT",
    "time_limit_ms": 10000, "memory_limit_kb": 262144, "max_score": 100,
    "checker": "token"}))')
ole_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$ole_payload" "$BASE/api/admin/tasks") || fail "tao bai OLE that bai"
ole_id=$(echo "$ole_json" | json_get 'd["id"]')
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{
  "group": "sample", "input": "1\n", "output": "x\n"
}' "$BASE/api/admin/tasks/$ole_id/testcases/manual" >/dev/null \
  || fail "them test OLE that bai"
cat > "$WORK/ole.cpp" <<'CPP'
#include <cstdio>
int main() {
    static char buf[1 << 20];
    for (int i = 0; i < (1 << 20); i++) buf[i] = 'x';
    for (int i = 0; i < 70; i++) { fwrite(buf, 1, 1 << 20, stdout); fputc('\n', stdout); }
    return 0;
}
CPP
ole_sid=$(submit_t "$ole_id" "$WORK/ole.cpp" "OLE")
v=$(wait_verdict_t "$ole_id" "$ole_sid" "OLE")
[ "$v" = "OLE" ] || fail "bai in ~70 MB: verdict=$v (ky vong OLE)"
log "OLE OK: in vuot 64 MB -> verdict=OLE"

# ---------------------------------------------------------------------------
# 20. De quy sau khong RTE (Windows dung cua so stack 512 MB - xem unit test)
# ---------------------------------------------------------------------------
deep_payload=$(python3 -c 'print(__import__("json").dumps({
    "code": "DEEP", "title": "De quy sau", "io_mode": "stdio",
    "input_file": "DEEP.INP", "output_file": "DEEP.OUT",
    "time_limit_ms": 5000, "memory_limit_kb": 262144, "max_score": 100,
    "checker": "token"}))')
deep_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$deep_payload" "$BASE/api/admin/tasks") || fail "tao bai DEEP that bai"
deep_id=$(echo "$deep_json" | json_get 'd["id"]')
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{
  "group": "sample", "input": "1\n", "output": "100000\n"
}' "$BASE/api/admin/tasks/$deep_id/testcases/manual" >/dev/null \
  || fail "them test DEEP that bai"
cat > "$WORK/deep.cpp" <<'CPP'
#include <cstdio>
__attribute__((noinline)) static long long f(long long n) { return n == 0 ? 0 : f(n - 1) + 1; }
int main() { printf("%lld\n", f(100000)); return 0; }
CPP
deep_sid=$(submit_t "$deep_id" "$WORK/deep.cpp" "DEEP")
v=$(wait_verdict_t "$deep_id" "$deep_sid" "DEEP")
[ "$v" = "AC" ] || fail "de quy sau 100000: verdict=$v (ky vong AC, khong RTE)"
log "de quy sau OK: N=100000 khong RTE"

# ---------------------------------------------------------------------------
# 21. Scoreboard Freeze / Unfreeze: cong khai an, admin ?judge=1 xem that
# ---------------------------------------------------------------------------
curl -sf -b "$ADMIN_JAR" -X POST "$BASE/api/admin/contests/$cid_e2e/freeze" >/dev/null \
  || fail "dong bang that bai"
# Dam bao bai nop sau do co created_ts > freeze_at (khac giay voi moc dong bang).
sleep 1
fz=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/contests" | \
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(c["is_frozen"] for c in d if c["id"]==int(sys.argv[1])))' "$cid_e2e")
[ "$fz" = "1" ] || fail "is_frozen=$fz sau freeze (ky vong 1)"
log "freeze OK: is_frozen=1, freeze_at=now"

# SV002 (chua nop gi) nop bai SAU moc dong bang.
stu2_user=$(echo "$imp" | json_get 'd["accounts"][1]["username"]')
stu2_pass=$(echo "$imp" | json_get 'd["accounts"][1]["password"]')
STUDENT2_JAR="$(mktemp)"
curl -sf -c "$STUDENT2_JAR" -H 'Content-Type: application/json' \
  -d "{\"username\":\"$stu2_user\",\"password\":\"$stu2_pass\"}" "$BASE/api/login" >/dev/null \
  || fail "dang nhap $stu2_user that bai"
payload=$(python3 -c '
import json, pathlib, sys
print(json.dumps({"task_id": int(sys.argv[1]), "language": "cpp",
                  "code": pathlib.Path(sys.argv[2]).read_text(encoding="utf-8")}))' \
  "$perm_id" "$WORK/perm_ok.cpp")
frozen_sid=$(curl -sf -b "$STUDENT2_JAR" -H 'Content-Type: application/json' \
  -d "$payload" "$BASE/api/submit" | json_get 'd["id"]') || fail "nop sau dong bang that bai"
for i in $(seq 1 180); do
  st=$(curl -sf -b "$STUDENT2_JAR" "$BASE/api/submissions?task_id=$perm_id" | \
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$frozen_sid")
  case "$st" in PENDING | RUNNING) sleep 1 ;; *) break ;; esac
done
[ "$st" = "AC" ] || fail "bai sau dong bang van phai cham that: status=$st"

# Cong khai: cell SV002/PERM bi an (state=frozen, status=?), khong cong diem.
board_pub=$(curl -sf "$BASE/api/ranking?contest_id=$cid_e2e") || fail "ranking cong khai that bai"
echo "$board_pub" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["frozen"] is True, d
row = next((r for r in d["rows"] if r["username"] == sys.argv[1]), None)
assert row is not None, "SV002 khong co tren bang"
cell = next(c for c, t in zip(row["cells"], d["tasks"]) if t["code"] == "PERM")
assert cell["state"] == "frozen" and cell["status"] == "?", cell
assert cell["score"] == 0.0, cell
print("cong khai: cell frozen status=? score=0")
' "$stu2_user" || fail "bang cong khai khong an ket qua sau dong bang"

# Admin ?judge=1: xem that ket qua.
board_judge=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/ranking?contest_id=$cid_e2e&judge=1") || fail "ranking judge that bai"
echo "$board_judge" | python3 -c '
import json, sys
d = json.load(sys.stdin)
row = next(r for r in d["rows"] if r["username"] == sys.argv[1])
cell = next(c for c, t in zip(row["cells"], d["tasks"]) if t["code"] == "PERM")
assert cell["state"] == "ac" and cell["score"] > 0, cell
print("admin judge=1: cell ac score=%.2f" % cell["score"])
' "$stu2_user" || fail "admin khong xem that duoc trong ky dong bang"

# Thi sinh khong duoc xem that chi bang ?judge=1.
board_stu=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/ranking?contest_id=$cid_e2e&judge=1") || fail "ranking student judge that bai"
echo "$board_stu" | python3 -c '
import json, sys
d = json.load(sys.stdin)
row = next(r for r in d["rows"] if r["username"] == sys.argv[1])
cell = next(c for c, t in zip(row["cells"], d["tasks"]) if t["code"] == "PERM")
assert cell["state"] == "frozen", "thi sinh khong duoc phep xem that: %r" % cell
' "$stu2_user" || fail "?judge=1 bi loi cho thi sinh"
log "freeze: cong khai an '?', admin ?judge=1 xem that, thi sinh bi chan"

# Giai bang: bang cong khai hien that ngay.
curl -sf -b "$ADMIN_JAR" -X POST "$BASE/api/admin/contests/$cid_e2e/unfreeze" >/dev/null \
  || fail "giai bang that bai"
board_pub=$(curl -sf "$BASE/api/ranking?contest_id=$cid_e2e") || fail "ranking sau giai bang that bai"
echo "$board_pub" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["frozen"] is False, d
row = next(r for r in d["rows"] if r["username"] == sys.argv[1])
cell = next(c for c, t in zip(row["cells"], d["tasks"]) if t["code"] == "PERM")
assert cell["state"] == "ac" and cell["score"] > 0, cell
print("giai bang: cell ac score=%.2f" % cell["score"])
' "$stu2_user" || fail "sau giai bang van thay dong bang"
rm -f "$STUDENT2_JAR"
log "unfreeze OK: cong khai hien that ket qua ngay"

# ---------------------------------------------------------------------------
# 22. Bang diem truc tiep: current_user_id + hang doi cham (ticker bar)
# ---------------------------------------------------------------------------
# Chua dang nhap: current_user_id null.
anon=$(curl -sf "$BASE/api/ranking") || fail "ranking (khong dang nhap) that bai"
echo "$anon" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert "current_user_id" in d, d.keys()
assert d["current_user_id"] is None, d["current_user_id"]
' || fail "current_user_id khong null khi chua dang nhap"

# Dang nhap SV001: current_user_id khop voi phien.
me_id=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/me" | json_get 'd["user_id"]') || fail "lay /api/me that bai"
mine=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/ranking") || fail "ranking (dang nhap) that bai"
echo "$mine" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["current_user_id"] == int(sys.argv[1]), (d["current_user_id"], sys.argv[1])
' "$me_id" || fail "current_user_id khong khop phien dang nhap"
log "current_user_id OK: null khi le, khop phien khi dang nhap"

# Hang doi cham truc tiep: nop bai SLOW (python sleep) va bat queue trong luc chay.
slow_payload=$(python3 -c 'print(__import__("json").dumps({
    "code": "SLOW", "title": "Cham cham", "io_mode": "stdio",
    "input_file": "SLOW.INP", "output_file": "SLOW.OUT",
    "time_limit_ms": 4000, "memory_limit_kb": 262144, "max_score": 100,
    "checker": "token"}))')
slow_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$slow_payload" "$BASE/api/admin/tasks") || fail "tao bai SLOW that bai"
slow_id=$(echo "$slow_json" | json_get 'd["id"]')
curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' -d '{
  "group": "sample", "input": "1\n", "output": "3\n"
}' "$BASE/api/admin/tasks/$slow_id/testcases/manual" >/dev/null \
  || fail "them test SLOW that bai"
cat > "$WORK/slow.py" <<'PYCODE'
import time
time.sleep(6)
print(3)
PYCODE
payload=$(python3 -c '
import json, pathlib, sys
print(json.dumps({"task_id": int(sys.argv[1]), "language": "python",
                  "code": pathlib.Path(sys.argv[2]).read_text(encoding="utf-8")}))' \
  "$slow_id" "$WORK/slow.py")
slow_sid=$(curl -sf -b "$STUDENT_JAR" -H 'Content-Type: application/json' \
  -d "$payload" "$BASE/api/submit" | json_get 'd["id"]') || fail "nop bai SLOW that bai"

# Bat queue trong luc dang cham (time limit 4000ms -> chay ~4s).
found_testing=""
for i in $(seq 1 40); do
  q=$(curl -sf "$BASE/api/ranking/queue") || fail "lay queue that bai"
  got=$(echo "$q" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert isinstance(d.get("items"), list), d
assert "testing" in d and "queued" in d, d
hit = [x for x in d["items"] if x["kind"] == "testing" and x["task_code"] == "SLOW"]
if hit:
    x = hit[0]
    assert x["username"] and x["submission_id"] > 0, x
    assert "done" in x and "total" in x, x
    print("HIT")
')
  if [ "$got" = "HIT" ]; then found_testing="1"; break; fi
  sleep 0.3
done
[ -n "$found_testing" ] || fail "queue khong bat duoc bai DANG cham (SLOW)"

# Sau khi chay xong: hang doi khong con bai SLOW.
for i in $(seq 1 60); do
  st=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$slow_id" | \
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$slow_sid")
  case "$st" in PENDING | RUNNING) sleep 1 ;; *) break ;; esac
done
q=$(curl -sf "$BASE/api/ranking/queue") || fail "lay queue sau do that bai"
echo "$q" | python3 -c '
import json, sys
d = json.load(sys.stdin)
left = [x for x in d["items"] if x["task_code"] == "SLOW"]
assert not left, left
' || fail "queue van thay bai SLOW sau khi cham xong"
log "queue ticker OK: bat duoc bai DANG cham, sach sau khi xong"

# ---------------------------------------------------------------------------
# 23. Quan ly tai khoan: mat khau co chu hoa, sua thong tin, doi MK, xoa
# ---------------------------------------------------------------------------
gen=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"n": 2, "prefix": "QAA", "start": 1, "width": 3, "password_len": 6}' \
  "$BASE/api/admin/users/generate") || fail "tao tai khoan QAA that bai"
qa1_user=$(echo "$gen" | json_get 'd["accounts"][0]["username"]')
qa1_pass=$(echo "$gen" | json_get 'd["accounts"][0]["password"]')
qa2_user=$(echo "$gen" | json_get 'd["accounts"][1]["username"]')
qa2_pass=$(echo "$gen" | json_get 'd["accounts"][1]["password"]')
[ "$qa1_user" = "QAA001" ] || fail "SBD ky vong QAA001, thuc te $qa1_user"

# Mat khau sinh ra:6-8 ky tu, co chu hoa + chu thuong + so, khong ky tu nham.
python3 -c '
import sys
for p in sys.argv[1].split():
    assert 6 <= len(p) <= 8, p
    assert any(c.isupper() for c in p), p
    assert any(c.islower() for c in p), p
    assert any(c.isdigit() for c in p), p
    assert not set(p) & set("0Oo1lI"), p
' "$qa1_pass $qa2_pass" || fail "mat khau sinh ra khong dat: $qa1_pass / $qa2_pass"
log "mat khau ngau nhien OK: $qa1_pass (chu hoa + thuong + so, khong ky tu nham)"

# Lay id dua tren SBD.
users_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users") || fail "danh sach tai khoan that bai"
qa1_id=$(echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print(next(u["id"] for u in d["users"] if u["username"] == sys.argv[1]))' "$qa1_user")
qa2_id=$(echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print(next(u["id"] for u in d["users"] if u["username"] == sys.argv[1]))' "$qa2_user")
admin_id=$(echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print(next(u["id"] for u in d["users"] if u["username"] == "admin"))')

# Sua thong tin (full_name / class_name / username).
r=$(curl -sf -b "$ADMIN_JAR" -X PUT -H 'Content-Type: application/json' \
  -d '{"username": "QAA001", "full_name": "Nguyen Van Binh", "class_name": "12A9"}' \
  "$BASE/api/admin/users/$qa1_id") || fail "sua thong tin that bai"
echo "$r" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d.get("ok") is True, d' \
  || fail "sua thong tin khong tra ok"
users_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users")
echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
u = next(x for x in d["users"] if x["id"] == int(sys.argv[1]))
assert u["full_name"] == "Nguyen Van Binh", u
assert u["class_name"] == "12A9", u
' "$qa1_id" || fail "thong tin khong duoc cap nhat"

# Trung SBD bi chan.
code=$(curl -s -o "$WORK/dup.json" -w '%{http_code}' -b "$ADMIN_JAR" -X PUT \
  -H 'Content-Type: application/json' -d "{\"username\": \"$qa2_user\"}" \
  "$BASE/api/admin/users/$qa1_id")
[ "$code" = "400" ] || fail "trung SBD phai bi chan (http=$code): $(cat "$WORK/dup.json")"
log "sua thong tin OK: ho ten/lop cap nhat, trung SBD bi chan"

# Doi mat khau ngau nhien -> dang nhap bang mat khau moi.
r=$(curl -sf -b "$ADMIN_JAR" -X PUT -H 'Content-Type: application/json' \
  -d '{}' "$BASE/api/admin/users/$qa1_id/password") || fail "doi mat khau ngau nhien that bai"
qa1_new=$(echo "$r" | json_get 'd["password"]')
[ -n "$qa1_new" ] || fail "doi mat khau khong tra password"
QJAR="$(mktemp)"
code=$(curl -s -o "$WORK/login1.json" -w '%{http_code}' -c "$QJAR" -H 'Content-Type: application/json' \
  -d "{\"username\": \"$qa1_user\", \"password\": \"$qa1_new\"}" "$BASE/api/login")
[ "$code" = "200" ] || fail "dang nhap bang mat khau moi that bai: $(cat "$WORK/login1.json")"
users_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users")
echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
u = next(x for x in d["users"] if x["id"] == int(sys.argv[1]))
assert u["plain_ticket_pwd"] == sys.argv[2], (u["plain_ticket_pwd"], sys.argv[2])
' "$qa1_id" "$qa1_new" || fail "initial_password khong duoc cap nhat"

# Doi mat khau tuy chinh -> dang nhap lai.
r=$(curl -sf -b "$ADMIN_JAR" -X PUT -H 'Content-Type: application/json' \
  -d '{"password": "MatKhauMoi9"}' "$BASE/api/admin/users/$qa1_id/password") \
  || fail "doi mat khau tuy chinh that bai"
code=$(curl -s -o "$WORK/login2.json" -w '%{http_code}' -c "$QJAR" -H 'Content-Type: application/json' \
  -d "{\"username\": \"$qa1_user\", \"password\": \"MatKhauMoi9\"}" "$BASE/api/login")
[ "$code" = "200" ] || fail "dang nhap bang mat khau tuy chinh that bai: $(cat "$WORK/login2.json")"
log "doi mat khau OK: ngau nhien + tuy chinh, dang nhap duoc bang mat khau moi"

# Admin goc khong doi username duoc.
code=$(curl -s -o "$WORK/adm.json" -w '%{http_code}' -b "$ADMIN_JAR" -X PUT \
  -H 'Content-Type: application/json' -d '{"username": "admin2"}' \
  "$BASE/api/admin/users/$admin_id")
[ "$code" = "400" ] || fail "doi username admin phai bi chan (http=$code)"

# Xoa tai khoan thi sinh (co bai nop se cascade).
curl -sf -c "$QJAR" -H 'Content-Type: application/json' \
  -d "{\"username\": \"$qa2_user\", \"password\": \"$qa2_pass\"}" "$BASE/api/login" >/dev/null \
  || fail "dang nhap $qa2_user that bai"
sub=$(curl -sf -b "$QJAR" -H 'Content-Type: application/json' \
  -d "{\"task_id\": $task_id, \"language\": \"cpp\", \"code\": \"#include <cstdio>\\nint main(){puts(\\\"6\\\");}\"}" \
  "$BASE/api/submit") || fail "nop bai $qa2_user that bai"
qa2_sub=$(echo "$sub" | json_get 'd["id"]')
for i in $(seq 1 120); do
  st=$(curl -sf -b "$QJAR" "$BASE/api/submissions?task_id=$task_id" | \
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$qa2_sub")
  case "$st" in PENDING | RUNNING) sleep 1 ;; *) break ;; esac
done
curl -sf -b "$ADMIN_JAR" -X DELETE "$BASE/api/admin/users/$qa2_id" >/dev/null \
  || fail "xoa tai khoan thi sinh that bai"
users_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users")
echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert not any(u["id"] == int(sys.argv[1]) for u in d["users"]), "van con tai khoan sau xoa"
' "$qa2_id" || fail "tai khoan khong bien mat sau DELETE"
subs_left=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/submissions" | \
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(sum(1 for s in d["submissions"] if s["user_id"]==int(sys.argv[1])))' "$qa2_id")
[ "$subs_left" = "0" ] || fail "con $subs_left bai nop cua tai khoan da xoa"

# Chan xoa admin.
code=$(curl -s -o "$WORK/deladmin.json" -w '%{http_code}' -b "$ADMIN_JAR" -X DELETE \
  "$BASE/api/admin/users/$admin_id")
[ "$code" = "400" ] || fail "xoa admin phai bi chan (http=$code): $(cat "$WORK/deladmin.json")"
rm -f "$QJAR"
log "xoa tai khoan OK: cascade bai nop, chan xoa admin"

# 24. Don vi (truong): seed 2 truong, CRUD, gan khi tao thi sinh, hien tren bang diem.
schools_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/schools") || fail "lay danh sach don vi that bai"
echo "$schools_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
names = [s["name"] for s in d]
assert "Trường THPT Lào Cai" in names, names
assert "Trường THCS Lê Quý Đôn" in names, names
assert all(s["id"] > 0 for s in d), d
' || fail "seed 2 truong mac dinh thieu"
sc_json=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"name": "Truong Test E2E", "logo_url": "https://example.org/logo.png"}' \
  "$BASE/api/admin/schools") || fail "tao don vi that bai"
sc_id=$(echo "$sc_json" | json_get 'd["id"]')
[ -n "$sc_id" ] || fail "tao don vi khong tra id"
code=$(curl -s -o "$WORK/scdup.json" -w '%{http_code}' -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"name": "Truong Test E2E"}' "$BASE/api/admin/schools")
[ "$code" = "400" ] || fail "ten don vi trung phai bi chan (http=$code)"
curl -sf -b "$ADMIN_JAR" -X PUT -H 'Content-Type: application/json' \
  -d '{"name": "Truong Test E2E Sua", "logo_url": "https://example.org/logo2.png"}' \
  "$BASE/api/admin/schools/$sc_id" >/dev/null || fail "sua don vi that bai"

# Gan don vi khi tao thi sinh hang loat + mat khau co chu hoa.
gen=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "{\"prefix\": \"QAS\", \"n\": 1, \"start\": 1, \"width\": 4, \"school_id\": $sc_id}" \
  "$BASE/api/admin/users/generate") || fail "tai khoan voi don vi that bai"
qa_s_user=$(echo "$gen" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["accounts"][0]["username"])')
qa_s_pass=$(echo "$gen" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["accounts"][0]["password"])')
echo "$qa_s_pass" | python3 -c '
import sys
p = sys.stdin.read().strip()
assert 6 <= len(p) <= 8, p
assert any(c.isupper() for c in p), p
assert any(c.islower() for c in p), p
assert any(c.isdigit() for c in p), p
assert not (set(p) & set("0Oo1lI")), p
' || fail "mat khau sinh tu dong khong dat yeu cau: $qa_s_pass"
users_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users") || fail "lay danh sach tai khoan that bai"
qa_s_id=$(echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print(next(u["id"] for u in d["users"] if u["username"] == sys.argv[1]))
' "$qa_s_user")
echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
u = next(x for x in d["users"] if x["username"] == sys.argv[1])
assert u["school_name"] == "Truong Test E2E Sua", u
assert u["school_id"] == int(sys.argv[2]), u
' "$qa_s_user" "$sc_id" || fail "thi sinh khong gan dung don vi"

# Bang diem co ten truong + lop.
ranking_json=$(curl -sf "$BASE/api/ranking") || fail "lay bang diem that bai"
echo "$ranking_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
r = next(x for x in d["rows"] if x["username"] == sys.argv[1])
assert r["school_name"] == "Truong Test E2E Sua", r
assert "class_name" in r and "school_logo" in r, r
' "$qa_s_user" || fail "bang diem thieu truong/lop"

# Bo gan don vi (school_id null) roi xoa don vi - thi sinh khong bi xoa.
curl -sf -b "$ADMIN_JAR" -X PUT -H 'Content-Type: application/json' \
  -d '{"username": "'"$qa_s_user"'", "full_name": "Thi sinh QAS", "class_name": "12X", "school_id": null}' \
  "$BASE/api/admin/users/$qa_s_id" >/dev/null || fail "bo gan don vi that bai"
users_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users")
echo "$users_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
u = next(x for x in d["users"] if x["username"] == sys.argv[1])
assert u["school_id"] is None and u["school_name"] == "", u
' "$qa_s_user" || fail "van con gan don vi sau PUT null"
curl -sf -b "$ADMIN_JAR" -X DELETE "$BASE/api/admin/schools/$sc_id" >/dev/null \
  || fail "xoa don vi that bai"
schools_json=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/schools")
echo "$schools_json" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert not any(s["id"] == int(sys.argv[1]) for s in d), d
assert any(s["name"] == "Trường THPT Lào Cai" for s in d), d
' "$sc_id" || fail "don vi khong bien mat sau DELETE"
curl -sf -b "$ADMIN_JAR" -X DELETE "$BASE/api/admin/users/$qa_s_id" >/dev/null \
  || fail "xoa thi sinh QAS that bai"
log "don vi (truong) OK: seed 2 truong, CRUD, gan khi tao thi sinh, hien tren bang diem"

# 25. Sidebar /ranking 3 khoi + phan quyen khoa chi tieu K (admin mo, thi sinh khoa).
html=$(curl -sf "$BASE/ranking") || fail "mo /ranking that bai"
echo "$html" | grep -q 'id="backHome"' || fail "thieu nut Quay ve cong thi sinh"
echo "$html" | grep -q 'class="legend-table"' || fail "thieu bang Màu ô"
echo "$html" | grep -q 'id="kHint"' || fail "thieu nhan (Chỉ giáo viên điều chỉnh)"
echo "$html" | grep -q 'class="info-card"' || fail "thieu khoi thong tin ky thi"
if echo "$html" | grep -q 'Về cổng thí sinh</a>'; then
  fail "van con lien ket chu cu o day sidebar"
fi
me=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/me") || fail "admin /api/me that bai"
echo "$me" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d.get("role")=="admin", d' \
  || fail "tai khoan admin khong doc duoc role"
gen=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"prefix": "QAK", "n": 1, "start": 1, "width": 4}' \
  "$BASE/api/admin/users/generate") || fail "tao thi sinh kiem thu K that bai"
qak_user=$(echo "$gen" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["accounts"][0]["username"])')
qak_pass=$(echo "$gen" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["accounts"][0]["password"])')
qak_id=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/users" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print(next(u["id"] for u in d["users"] if u["username"] == sys.argv[1]))
' "$qak_user")
rm -f "$WORK/qak.jar"
curl -sf -c "$WORK/qak.jar" -H 'Content-Type: application/json' \
  -d "{\"username\": \"$qak_user\", \"password\": \"$qak_pass\"}" "$BASE/api/login" >/dev/null \
  || fail "dang nhap thi sinh kiem thu K that bai"
kme=$(curl -sf -b "$WORK/qak.jar" "$BASE/api/me") || fail "thi sinh /api/me that bai"
echo "$kme" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d.get("role")=="student", d' \
  || fail "tai khoan thi sinh khong co role student"
curl -sf -b "$WORK/qak.jar" "$BASE/api/ranking" >/dev/null || fail "thi sinh xem /api/ranking that bai"
curl -sf -b "$ADMIN_JAR" -X DELETE "$BASE/api/admin/users/$qak_id" >/dev/null \
  || fail "xoa thi sinh kiem thu K that bai"
log "sidebar /ranking 3 khoi OK: nut quay ve, thong tin ky thi, bang Màu ô; K admin mo / thi sinh khoa"

# 26. Subtask (IOI/VOI): sinh 3 subtask 30-30-40, gioi han N/max_val tung subtask,
#     cham diem gom nhom (qua 100% test moi nhan diem) va hien tong hop trong chi tiet.
st_payload=$(python3 - "$ROOT" <<'PYEOF'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
print(json.dumps({
    "code_chuan": (root / "testdata/code_chuan.cpp").read_text(encoding="utf-8"),
    "language": "cpp",
    "sample_inp": (root / "testdata/sample.inp").read_text(encoding="utf-8"),
    "sample_out": (root / "testdata/sample.out").read_text(encoding="utf-8"),
    "max_n": 1000, "max_val": 1000000000, "min_val": None, "num_tests": 10,
    "structure_hint": "auto",
    "subtasks": [
        {"num_tests": 6, "weight": 30, "max_n": 100, "min_val": None, "max_val": 100, "special": "general"},
        {"num_tests": 6, "weight": 30, "max_n": 5000, "min_val": None, "max_val": 100000, "special": "general"},
        {"num_tests": 8, "weight": 40, "max_n": 100000, "min_val": None, "max_val": 1000000000, "special": "general"},
    ],
}))
PYEOF
)
st=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$st_payload" "$BASE/api/admin/tasks/$task_id/testgen") || fail "testgen subtask that bai"
st_mode=$(echo "$st" | json_get 'd["scoring_mode"]')
[ "$st_mode" = "subtask" ] || fail "scoring_mode khong chuyen sang subtask ($st_mode)"
st_n=$(echo "$st" | json_get 'len(d["tests"])')
[ "$st_n" -eq 20 ] || fail "subtask 6+6+8 phai sinh 20 test (thuc te $st_n)"

# Danh sach test co subtask + ty trong; so test va ty trong tung nhom dung mau.
tcs=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tasks/$task_id/testcases") || fail "lay testcases that bai"
echo "$tcs" | python3 -c '
import json, sys, collections
rows = json.load(sys.stdin)
cnt = collections.Counter(r["subtask"] for r in rows)
assert cnt[1] == 6 and cnt[2] == 6 and cnt[3] == 8, dict(cnt)
for st, w in ((1, 30.0), (2, 30.0), (3, 40.0)):
    ws = {r["subtask_weight"] for r in rows if r["subtask"] == st}
    assert ws == {w}, (st, ws)
' || fail "so test / ty trong tung subtask sai"

# Moi test: N <= max_n va moi gia tri <= max_val cua subtask tuong ung.
export E2E_BASE="$BASE" E2E_ADMIN_JAR="$ADMIN_JAR"
python3 -c '
import json, sys, subprocess, os, collections
rows = json.load(sys.stdin)
base = os.environ["E2E_BASE"]
jar = os.environ["E2E_ADMIN_JAR"]
lim = {1: (100, 100), 2: (5000, 100000), 3: (100000, 1000000000)}
by_id = {r["id"]: r for r in rows}
# doc input tung test
for r in rows:
    max_n, max_val = lim[r["subtask"]]
    url = base + "/api/admin/testcases/%d/data?kind=input" % r["id"]
    out = subprocess.check_output(["curl", "-sf", "-b", jar, url])
    toks = out.split()
    assert toks, r
    n = int(toks[0])
    assert n <= max_n, ("N vuot max_n", r["subtask"], n, max_n)
    vals = [int(x) for x in toks[1:]]
    if vals:
        assert max(vals) <= max_val, ("value vuot max_val", r["subtask"], max(vals), max_val)
' <<<"$tcs" || fail "test vi pham gioi han N / max_val cua subtask"
log "testgen subtask OK: 20 test (6/6/8), ty trong 30/30/40, gioi han N va max_val dung"

# Bai chi chay duoc N <= 100: qua Subtask 1, TLE o Subtask 2 & 3 -> 30% diem.
slow_src="$WORK/st_slow.cpp"
cat > "$slow_src" <<'CPPEOF'
#include <cstdio>
int main() {
    freopen("SUM.INP", "r", stdin); freopen("SUM.OUT", "w", stdout);
    long long n; if (scanf("%lld", &n) != 1) return 0;
    long long s = 0, x;
    for (long long i = 0; i < n; i++) { if (scanf("%lld", &x) != 1) return 0; s += x; }
    if (n > 100) { for (;;) { } }
    printf("%lld\n", s);
    return 0;
}
CPPEOF
sub1=$(curl -sf -b "$STUDENT_JAR" -H 'Content-Type: application/json' \
  -d "$(python3 -c 'import json,pathlib,sys; print(json.dumps({"task_id": int(sys.argv[1]), "language": "cpp", "code": pathlib.Path(sys.argv[2]).read_text()}))' "$task_id" "$slow_src")" \
  "$BASE/api/submit") || fail "nop bai N<=100 that bai"
sub1_id=$(echo "$sub1" | json_get 'd["id"]')
for i in $(seq 1 180); do
  stv=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$task_id" | \
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$sub1_id")
  case "$stv" in PENDING | RUNNING) sleep 1 ;; *) break ;; esac
done
case "$stv" in AC | PARTIAL) ;; *) fail "bai N<=100 khong cham duoc (status=$stv)" ;; esac
sc1=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$task_id" | \
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["score"] for s in d if s["id"]==int(sys.argv[1])))' "$sub1_id")
python3 -c 'import sys; s=float(sys.argv[1]); assert abs(s - 30.0) < 0.01, s' "$sc1" \
  || fail "bai chi chay N<=100 phai nhan dung 30% (thuc te $sc1)"
log "subtask scoring OK: bai N<=100 nhan 30.0 diem (qua ST1, TLE ST2+ST3)"

# Bai sai test sample trong Subtask 1 -> diem Subtask 1 = 0.
wrong_src="$WORK/st_wrong.cpp"
cat > "$wrong_src" <<'CPPEOF'
#include <cstdio>
int main() {
    freopen("SUM.INP", "r", stdin); freopen("SUM.OUT", "w", stdout);
    long long n; if (scanf("%lld", &n) != 1) return 0;
    long long s = 0, x;
    for (long long i = 0; i < n; i++) { if (scanf("%lld", &x) != 1) return 0; s += x; }
    if (n == 3) { printf("0\n"); return 0; }
    printf("%lld\n", s);
    return 0;
}
CPPEOF
sub2=$(curl -sf -b "$STUDENT_JAR" -H 'Content-Type: application/json' \
  -d "$(python3 -c 'import json,pathlib,sys; print(json.dumps({"task_id": int(sys.argv[1]), "language": "cpp", "code": pathlib.Path(sys.argv[2]).read_text()}))' "$task_id" "$wrong_src")" \
  "$BASE/api/submit") || fail "nop bai sai sample that bai"
sub2_id=$(echo "$sub2" | json_get 'd["id"]')
for i in $(seq 1 180); do
  stv2=$(curl -sf -b "$STUDENT_JAR" "$BASE/api/submissions?task_id=$task_id" | \
    python3 -c 'import json,sys; d=json.load(sys.stdin); print(next(s["status"] for s in d if s["id"]==int(sys.argv[1])))' "$sub2_id")
  case "$stv2" in PENDING | RUNNING) sleep 1 ;; *) break ;; esac
done
curl -sf -b "$ADMIN_JAR" "$BASE/api/submissions/$sub2_id" > "$WORK/st_detail.json" \
  || fail "xem chi tiet bai subtask that bai"
python3 - "$WORK/st_detail.json" <<'PYEOF'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d.get("scoring_mode") == "subtask", d.get("scoring_mode")
st1 = [r for r in d["results"] if r.get("subtask") == 1]
assert len(st1) == 6, len(st1)
ac = sum(1 for r in st1 if r["verdict"] == "AC")
assert ac < len(st1), "bai sai sample phai khong pass du Subtask 1"
# Diem Subtask 1 = 0: khong du 100% test AC -> moi test trong nhom nhan 0.
assert all(r["score"] == 0 for r in st1), [r["score"] for r in st1]
PYEOF
case "$stv2" in AC | PARTIAL) ;; *) fail "bai sai sample khong cham duoc (status=$stv2)" ;; esac
log "subtask scoring OK: bai that 1 test Subtask 1 nhan 0 diem nhom do"

# ---------------------------------------------------------------------------
# X. Che do Offline/Online + Cloudflare Tunnel + sao luu du lieu + cooldown
# ---------------------------------------------------------------------------
# X1. Mat dinh la offline + /api/runtime cong khai.
rt=$(curl -sf "$BASE/api/runtime") || fail "/api/runtime that bai"
[ "$(echo "$rt" | json_get 'd["mode"]')" = "offline" ] || fail "mode mat dinh khong phai offline: $rt"
[ "$(echo "$rt" | json_get 'd["cooldown_secs"]')" = "0" ] || fail "offline thi cooldown phai 0"
log "/api/runtime: offline + cooldown=0 OK"

# X2. Admin xem trang thai tunnel.
tun=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tunnel") || fail "GET /api/admin/tunnel that bai"
[ "$(echo "$tun" | json_get 'd["mode"]')" = "offline" ] || fail "tunnel mode khong phai offline: $tun"
log "GET /api/admin/tunnel OK"

# X3. Chuyen sang online -> tu dong sao luu lcoj.db.
rm -rf backups
mt=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"mode":"online"}' "$BASE/api/admin/tunnel/mode") || fail "POST tunnel/mode online that bai"
[ "$(echo "$mt" | json_get 'd["mode"]')" = "online" ] || fail "khong chuyen duoc online: $mt"
nbak=$(ls -1 backups/lcoj_backup_*.db 2>/dev/null | wc -l | tr -d ' ')
[ "$nbak" -ge 1 ] || fail "khong tao duoc backup khi chuyen sang online"
bmagic=$(head -c 15 "backups/$(ls backups | head -1)")
[ "$bmagic" = "SQLite format 3" ] || fail "tep backup khong phai SQLite: $bmagic"
log "sang online -> backup OK ($nbak ban, magic SQLite)"

# X4. Tai ban sao luu qua API admin.
dl="$WORK/backup_download.db"
hdrs=$(curl -s -D - -o "$dl" -b "$ADMIN_JAR" "$BASE/api/admin/backup/download")
echo "$hdrs" | head -1 | grep -q ' 200 ' || fail "backup/download khong tra 200"
echo "$hdrs" | grep -qi 'content-disposition: attachment' || fail "thieu header attachment"
head -c 15 "$dl" | grep -q 'SQLite format 3' || fail "backup download khong phai SQLite"
log "GET /api/admin/backup/download OK"

# X5. Luu cau hinh Named Tunnel vao lcoj.toml.
cfg=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"public_url":"https://lcoj-test.trycloudflare.com","tunnel_token":"e2e-test-token-123"}' \
  "$BASE/api/admin/tunnel/config") || fail "POST tunnel/config that bai"
grep -q 'tunnel_token = "e2e-test-token-123"' lcoj.toml || fail "lcoj.toml khong chua tunnel_token"
grep -q 'public_url = "https://lcoj-test.trycloudflare.com"' lcoj.toml || fail "lcoj.toml khong chua public_url"
tun2=$(curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tunnel") || fail "GET tunnel sau luu that bai"
[ "$(echo "$tun2" | json_get 'd["token_set"]')" = "True" ] || fail "token_set khong len true"
[ "$(echo "$tun2" | json_get 'd["configured_url"]')" = "https://lcoj-test.trycloudflare.com" ] || fail "configured_url sai"
log "luu tunnel_token + public_url vao lcoj.toml OK"

# X6. Cooldown nop bai chi bat khi online (mac dinh 5s, submit 2 lan lien tiep -> lan 2 = 429).
sleep 6   # cho cooldown cua cac buoc truoc het han (neu co)
cd_payload=$(python3 -c "
import json, pathlib, sys
print(json.dumps({'task_id': int(sys.argv[1]), 'language': 'cpp',
                  'code': pathlib.Path(sys.argv[2]).read_text(encoding='utf-8')}))" \
  "$task_id" "$ROOT/testdata/sum_stdio.cpp")
c1=$(curl -s -o "$WORK/cd1.json" -w '%{http_code}' -b "$STUDENT_JAR" \
  -H 'Content-Type: application/json' -d "$cd_payload" "$BASE/api/submit")
[ "$c1" = "200" ] || fail "submit lan 1 khi online phai 200, got $c1"
c2=$(curl -s -o "$WORK/cd2.json" -w '%{http_code}' -b "$STUDENT_JAR" \
  -H 'Content-Type: application/json' -d "$cd_payload" "$BASE/api/submit")
[ "$c2" = "429" ] || fail "submit lan 2 phai 429 do cooldown, got $c2 ($(cat "$WORK/cd2.json"))"
log "cooldown online OK: lan 1 = 200, lan 2 = 429"

# X7. Quay lai offline -> het cooldown, submit lai duoc.
mt2=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d '{"mode":"offline"}' "$BASE/api/admin/tunnel/mode") || fail "POST tunnel/mode offline that bai"
[ "$(echo "$mt2" | json_get 'd["mode"]')" = "offline" ] || fail "khong quay duoc offline"
sleep 1
rt2=$(curl -sf "$BASE/api/runtime") || fail "/api/runtime (offline) that bai"
[ "$(echo "$rt2" | json_get 'd["cooldown_secs"]')" = "0" ] || fail "offline thi cooldown phai 0"
c3=$(curl -s -o "$WORK/cd3.json" -w '%{http_code}' -b "$STUDENT_JAR" \
  -H 'Content-Type: application/json' -d "$cd_payload" "$BASE/api/submit")
[ "$c3" = "200" ] || fail "submit khi offline phai 200 (khong cooldown), got $c3"
log "offline lai -> submit OK (het cooldown)"

# X8. Trang FE da gan che do + QR (kiem tra static - luu tep tranh SIGPIPE voi pipefail).
curl -sf "$BASE/" > "$WORK/index_check.html" || fail "tai index.html that bai"
curl -sf "$BASE/admin" > "$WORK/admin_check.html" || fail "tai admin.html that bai"
curl -sf "$BASE/qrcode.js" > "$WORK/qrcode_check.js" || fail "tai qrcode.js that bai"
grep -q 'loadRuntimeMode' "$WORK/index_check.html" || fail "index.html thieu loadRuntimeMode"
grep -q 'tn_save' "$WORK/admin_check.html" || fail "admin.html thieu khui tunnel"
grep -q 'LCOJ_QR' "$WORK/qrcode_check.js" || fail "qrcode.js khong duoc phuc vu"
log "FE static: proctor conditional + admin tunnel + qrcode.js OK"

# ---------------------------------------------------------------------------
# Y. Nhieu Sample DMOJ + Rang buoc Subtask + KaTeX offline
# ---------------------------------------------------------------------------
# Y1. Tao bai moi voi 2 cum sample (note rieng) + constraints_text.
nt_payload=$(python3 - <<'PYEOF'
import json
print(json.dumps({
    "code": "SAMPLES_DEMO",
    "title": "Bai mau nhieu sample",
    "statement_text": "Tinh tong day so. Voi $a + b$ va dai so $x^2 + y^2$.",
    "input_spec": "Dau tien la N, sau do N so nguyen.",
    "output_spec": "In ra tong.",
    "constraints_text": "1 <= N <= 100\nSubtask 1 (60%): N <= 10\nSubtask 2 (40%): N <= 100",
    "samples": [
        {"input": "3\n1 2 3", "output": "6", "note": "Tong ba so"},
        {"input": "2\n4 5", "output": "9", "note": "Tong hai so"}
    ],
    "scoring_mode": "test"
}))
PYEOF
)
nt_id=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$nt_payload" "$BASE/api/admin/tasks" | json_get 'd["id"]') || fail "tao bai nhieu sample that bai"
curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tasks" > "$WORK/nt_list.json" || fail "doc danh sach bai that bai"
python3 - "$WORK/nt_list.json" "$nt_id" <<'PYEOF'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
tid = int(sys.argv[2])
t = next(x for x in d["tasks"] if x["id"] == tid)
assert "1 <= N <= 100" in (t.get("constraints_text") or ""), t.get("constraints_text")
s = t.get("samples") or []
assert len(s) == 2, s
assert s[0]["note"] == "Tong ba so" and s[1]["note"] == "Tong hai so", s
assert s[0]["input"] == "3\n1 2 3", repr(s[0]["input"])
# Dong bo 2 chieu: sample[0] -> sample_input/sample_output cho tab Tu sinh test.
assert t.get("sample_input") == s[0]["input"], (t.get("sample_input"), s[0]["input"])
assert t.get("sample_output") == s[0]["output"], (t.get("sample_output"), s[0]["output"])
print("luu nhieu sample + note + constraints + dong bo sample[0] OK")
PYEOF
log "Y1: luu nhieu Sample + constraints_text + dong bo sample[0] OK (id=$nt_id)"

# Y2. Bai cu chi co sample_input/sample_output -> API fallback 1 cum.
lg_payload=$(python3 - <<'PYEOF'
import json
print(json.dumps({
    "code": "LEGACY_SAMPLE",
    "title": "Bai cu chi co 1 sample",
    "sample_input": "5\n1 2 3 4 5",
    "sample_output": "15",
    "scoring_mode": "test"
}))
PYEOF
)
lg_id=$(curl -sf -b "$ADMIN_JAR" -H 'Content-Type: application/json' \
  -d "$lg_payload" "$BASE/api/admin/tasks" | json_get 'd["id"]') || fail "tao bai legacy that bai"
curl -sf -b "$ADMIN_JAR" "$BASE/api/admin/tasks" > "$WORK/lg_list.json"
python3 - "$WORK/lg_list.json" "$lg_id" <<'PYEOF'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
t = next(x for x in d["tasks"] if x["id"] == int(sys.argv[2]))
s = t.get("samples") or []
assert len(s) == 1, s
assert s[0]["input"] == "5\n1 2 3 4 5" and s[0]["output"] == "15", s
assert s[0]["note"] == "", s
assert (t.get("samples_json") or "") == "", t.get("samples_json")
print("fallback bai cu OK")
PYEOF
log "Y2: bai cu sample_input/output -> fallback 1 cum sample OK"

# Y3. Thi sinh xem danh sach: samples + subtask_weights (bai SUM da testgen subtask 30/30/40).
curl -sf -b "$STUDENT_JAR" "$BASE/api/tasks" > "$WORK/stu_tasks.json" || fail "student GET /api/tasks that bai"
python3 - "$WORK/stu_tasks.json" "$nt_id" "$task_id" <<'PYEOF'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
tasks = d["tasks"]
nt = next(x for x in tasks if x["id"] == int(sys.argv[2]))
assert len(nt.get("samples") or []) == 2, nt.get("samples")
assert nt["samples"][0]["note"] == "Tong ba so"
st = next(x for x in tasks if x["id"] == int(sys.argv[3]))
w = st.get("subtask_weights") or []
assert st.get("scoring_mode") == "subtask", st.get("scoring_mode")
ws = sorted(round(x["weight"], 1) for x in w)
assert ws == [30.0, 30.0, 40.0], w
print("student: samples 2 cum + subtask_weights", ws, "OK")
PYEOF
log "Y3: cong thi sinh nhan samples + subtask_weights tu dong OK"

# Y4. KaTeX offline duoc nhung va phuc vu 200.
for f in vendor/katex/katex.min.js vendor/katex/katex.min.css \
         vendor/katex/contrib/auto-render.min.js vendor/katex/fonts/KaTeX_Main-Regular.woff2; do
  code=$(curl -s -o "$WORK/katex_asset" -w '%{http_code}' "$BASE/$f")
  [ "$code" = "200" ] || fail "KaTeX $f HTTP $code"
  [ -s "$WORK/katex_asset" ] || fail "KaTeX $f rong"
done
curl -sf "$BASE/vendor/katex/katex.min.js" > "$WORK/katex.min.js" || fail "tai katex.min.js that bai"
grep -q "KaTeX" "$WORK/katex.min.js" || fail "katex.min.js noi dung sai"
curl -sf "$BASE/vendor/katex/fonts/KaTeX_Main-Regular.woff2" > "$WORK/katex.woff2" || fail "tai font woff2 that bai"
magic=$(head -c 4 "$WORK/katex.woff2")
[ "$magic" = "wOF2" ] || fail "font woff2 sai magic ($magic)"
curl -sf "$BASE/app.js" > "$WORK/app_check.js" || fail "tai app.js that bai"
curl -sf "$BASE/app.css" > "$WORK/app_check.css" || fail "tai app.css that bai"
grep -q 'vendor/katex/katex.min.js' "$WORK/index_check.html" || fail "index.html chua nhung katex"
grep -q 'vendor/katex/katex.min.js' "$WORK/admin_check.html" || fail "admin.html chua nhung katex"
grep -q 'lcojRenderMath' "$WORK/app_check.js" || fail "app.js thieu lcojRenderMath"
log "Y4: KaTeX css/js/auto-render/fonts phuc vu 200 + nhung vao HTML OK"

# Y5. F1 Live Telemetry HUD (Antonelli 2026): an mac dinh, hien khi nop bai, 3 che do sector.
grep -q 'id="f1hud"' "$WORK/index_check.html" || fail "index.html thieu #f1hud"
grep -q 'id="f1hud" class="f1hud" hidden' "$WORK/index_check.html" || fail "HUD khong an mac dinh (hidden)"
grep -q 'f1hud-close' "$WORK/index_check.html" || fail "index.html thieu nut x f1hud-close"
grep -q 'f1hud-sepline' "$WORK/index_check.html" || fail "index.html thieu duong cyan phan cach"
grep -q 'f1OnSubmit' "$WORK/index_check.html" || fail "index.html thieu goi f1OnSubmit khi nop bai"
grep -q 'function f1OnSubmit' "$WORK/app_check.js" || fail "app.js thieu f1OnSubmit"
grep -q 'function f1Close' "$WORK/app_check.js" || fail "app.js thieu f1Close"
grep -q "role === 'admin'" "$WORK/app_check.js" || fail "app.js khong tat HUD cho admin"
grep -q 'f1hud-mode-progress' "$WORK/app_check.js" || fail "app.js thieu che do progress n<=1"
grep -q 'f1hud-mode-cols' "$WORK/app_check.js" || fail "app.js thieu che do 2..5 cot"
grep -q 'f1hud-mode-collapsed' "$WORK/app_check.js" || fail "app.js thieu che do n>5 gon"
grep -q 'TEST ' "$WORK/app_check.js" || fail "app.js thieu nhan TEST x/y"
grep -q '#a855f7' "$WORK/app_check.js" || fail "app.js thieu mau muc tim sector"
grep -q '/ranking' "$WORK/app_check.js" || fail "app.js header khong mo /ranking"
# Antonelli 2026: Cascadia, header #111318, cyan #00f5d4, body #161821, width 370.
grep -q 'Cascadia Code' "$WORK/app_check.css" || fail "app.css thieu font Cascadia Code"
grep -q 'font-style: normal !important' "$WORK/app_check.css" || fail "app.css khong ep font-style normal"
grep -q '#111318' "$WORK/app_check.css" || fail "app.css thieu mau header #111318"
grep -q '#00f5d4' "$WORK/app_check.css" || fail "app.css thieu duong cyan #00f5d4"
grep -q '#161821' "$WORK/app_check.css" || fail "app.css thieu mau body #161821"
grep -q 'width: 370px' "$WORK/app_check.css" || fail "app.css thieu width 370px"
grep -q 'border-radius: 50%' "$WORK/app_check.css" || fail "app.css thieu logo tron"
# Khong in nghieng.
if grep -q 'font-style: italic' "$WORK/app_check.css"; then fail "app.css co font-style italic"; fi
# Khong emoji trang tri trong vung F1 HUD.
python3 - "$WORK/index_check.html" << 'PYEOF'
import re, sys
html = open(sys.argv[1], encoding="utf-8", errors="replace").read()
i = html.find('id="f1hud"')
assert i >= 0, "thieu f1hud"
region = html[i:i+2500]
if re.search(r"[\U0001F300-\U0001FAFF]", region):
    sys.exit("emoji trong f1hud")
print("f1hud khong co emoji OK")
PYEOF
# API HUD: 401 khi chua dang nhap (khong lo du lieu).
hud_code=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/api/tasks/1/hud")
[ "$hud_code" = "401" ] || fail "GET /api/tasks/1/hud khong 401 khi anonymous (nhan $hud_code)"
# Dang nhap cookie roi goi HUD -> 200 + JSON.
HUD_JAR="$WORK/hud.jar"
hud_code=$(curl -s -o "$WORK/hud_login.json" -w '%{http_code}' -c "$HUD_JAR" -H 'Content-Type: application/json' \
  -d "{\"username\":\"$stu_user\",\"password\":\"$stu_pass\"}" "$BASE/api/login")
[ "$hud_code" = "200" ] || fail "dang nhap cho HUD that bai ($hud_code)"
tasks_json=$(curl -sf -b "$HUD_JAR" "$BASE/api/tasks") || fail "GET /api/tasks that bai"
task_hud_id=$(echo "$tasks_json" | json_get 'd["tasks"][0]["id"]')
[ -n "$task_hud_id" ] || fail "khong co task nao de test HUD"
hud_code=$(curl -s -o "$WORK/hud.json" -w '%{http_code}' -b "$HUD_JAR" "$BASE/api/tasks/$task_hud_id/hud")
[ "$hud_code" = "200" ] || fail "GET /api/tasks/:id/hud HTTP $hud_code: $(cat "$WORK/hud.json")"
python3 - "$WORK/hud.json" << 'PYEOF'
import json, sys
hud = json.load(open(sys.argv[1]))
for key in ("n", "subtasks", "progress", "total_score", "rank", "frozen", "gap"):
    assert key in hud, f"hud thieu key {key}"
assert isinstance(hud["n"], int) and hud["n"] >= 1, f"n sai: {hud['n']}"
if hud["n"] == 1:
    assert "total" in hud["progress"], "progress mode thieu total"
else:
    assert len(hud["subtasks"]) == hud["n"], f"subtasks {len(hud['subtasks'])} != n {hud['n']}"
    for s in hud["subtasks"]:
        assert s["state"] in ("none", "pending", "ac", "partial", "wrong", "fastest"), f"state sai {s['state']}"
print("HUD API OK n=", hud["n"], "frozen=", hud["frozen"], "rank=", hud["rank"])
PYEOF
# Freeze: API frozen=true, compute_board show_frozen=false -> khong lo hang moi cua nguoi khac.
curl -sf -b "$ADMIN_JAR" -X POST "$BASE/api/admin/contests/$cid_e2e/freeze" >/dev/null \
  || fail "freeze cho HUD test that bai"
hud_frozen=$(curl -sf -b "$HUD_JAR" "$BASE/api/tasks/$task_hud_id/hud" | json_get 'd["frozen"]')
[ "$hud_frozen" = "True" ] || fail "HUD frozen=True khi scoreboard dong bang (nhan $hud_frozen)"
# API dung show_frozen=false (khong co ?judge=1) -> hang cong khai bi dong bang.
curl -sf -b "$HUD_JAR" "$BASE/api/ranking" | python3 -c '
import json,sys
b=json.load(sys.stdin)
assert b.get("frozen") is True, "ranking khong frozen"
print("ranking frozen OK - khong lo hang moi")
'
curl -sf -b "$ADMIN_JAR" -X POST "$BASE/api/admin/contests/$cid_e2e/unfreeze" >/dev/null \
  || fail "unfreeze sau HUD test that bai"
hud_frozen2=$(curl -sf -b "$HUD_JAR" "$BASE/api/tasks/$task_hud_id/hud" | json_get 'd["frozen"]')
[ "$hud_frozen2" = "False" ] || fail "HUD frozen=False sau unfreeze (nhan $hud_frozen2)"
log "Y5: F1 HUD Antonelli - an mac dinh/nop bai/3 che do/Cascadia/FROZEN OK"

log "TOAN BO E2E PASS"
