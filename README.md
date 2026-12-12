# LCOJ-Judge

Online Judge dạng **một tệp thực thi duy nhất** (`lcoj-judge.exe`) viết bằng Rust, chạy trực tiếp trên Windows 10/11 và dùng
**MariaDB / MySQL** (mở trực tiếp bằng **HeidiSQL**). Toàn bộ giao diện HTML/CSS/JS được nhúng vào tệp thực thi bằng `include_str!`,
không cần cài thêm máy chủ web hay thư mục tài nguyên (mật khẩu gốc của thí sinh lưu ở cột `plain_ticket_pwd`, xem trực tiếp trên HeidiSQL).

## Vận hành 3 bước cho giáo viên

### Bước 1. Chuẩn bị MariaDB và trình biên dịch

1. Cài **MariaDB** (hoặc MySQL) trên máy chủ phòng thi, nhớ mật khẩu tài khoản `root`.
2. Cài **g++** (MSYS2 / MinGW-w64, bản hỗ trợ C++17) và **Python 3** nếu cần chấm Python. Ghi lại đường dẫn hai tệp này.
3. Mở **HeidiSQL**, tạo phiên mới với cùng thông tin đăng nhập để theo dõi dữ liệu. Không cần tạo cơ sở dữ liệu thủ công:
   LCOJ-Judge tự chạy `CREATE DATABASE IF NOT EXISTS lcoj CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;` và tự tạo toàn bộ bảng.

### Bước 2. Cấu hình và chạy `lcoj-judge.exe`

1. Đặt `lcoj-judge.exe` vào một thư mục, sao chép `lcoj.toml.example` thành `lcoj.toml` cạnh tệp `.exe` và sửa:

   ```toml
   [database]
   url = "mysql://root:MAT_KHAU@127.0.0.1:3306/lcoj"

   [tools]
   gpp = "C:/msys64/mingw64/bin/g++.exe"
   python = "C:/Python312/python.exe"
   ```

2. Nhấp đúp `lcoj-judge.exe` (hoặc chạy trong `cmd`). Khi thấy dòng `dang chay tai http://0.0.0.0:8080` là xong;
   server còn in danh sách `http://<IP LAN>:8080` (quét card mạng IPv4 nội bộ) để máy khác trong phòng thi truy cập.
3. Tài khoản quản trị mặc định: **`admin` / `admin123`** (hãy đổi ngay ở trang giáo viên, thẻ "Thí sinh", mục "Đổi mật khẩu").
4. Mở cổng 8080 trên tường lửa Windows để các máy thí sinh truy cập `http://<IP-máy-chủ>:8080`.

Mọi giá trị trong `lcoj.toml` có thể ghi đè bằng biến môi trường: `LCOJ_DATABASE_URL`, `LCOJ_PORT`, `LCOJ_BIND`, `LCOJ_GPP`,
`LCOJ_PYTHON`, `LCOJ_PARALLEL`, `LCOJ_CONFIG`.

### Bước 3. Tổ chức kỳ thi

Vào `http://<IP>:8080/admin`, đăng nhập `admin`:

| Việc cần làm | Nơi thực hiện |
| --- | --- |
| Đặt tên kỳ thi, giờ bắt đầu/kết thúc, chỉ tiêu **K**, logo trường | Thẻ "Kỳ thi" |
| Tạo bài (`TENBAI`), giới hạn, chế độ **Nhập/Xuất** `Auto / Stdio / File`, tên tệp `BAI1.INP` / `BAI1.OUT`, tải đề PDF | Thẻ "Bài thi" |
| Dán code chuẩn + `sample.inp` + `sample.out` + `N tối đa` rồi bấm **Tạo test tự động** | Thẻ "Tự sinh test" |
| Tạo **N** tài khoản hoặc nạp danh sách `.xlsx`, in phiếu bàn PDF (A4, lưới 2x8, có đường cắt) | Thẻ "Thí sinh" |
| Xuất bảng điểm CSV (UTF-8 BOM, đánh dấu Top **K**, cảnh báo đồng điểm) | Thẻ "Xuất kết quả" |
| Tải bộ test chuẩn Themis `Tasks/<TENBAI>/Test01/<TENBAI>.INP` và `.OUT` | Nút "Themis" ở thẻ "Bài thi" |

Các địa chỉ khác:

- `/` : cổng thí sinh (xem đề PDF, dán code hoặc tải tệp, xem kết quả từng test).
- `/ranking` : bảng điểm trực tiếp chiếu lên TV (ICPC VNOJ kết hợp IOI), cập nhật tức thì qua WebSocket `/ws/ranking`.
- `/proctor` : bảng điều khiển giám thị (lưới máy Online/Offline và ảnh bằng chứng vi phạm).

## Chế độ Nhập/Xuất thông minh

Mỗi bài có `io_mode`:

- `auto` (mặc định): trước khi chấm, judge quét mã nguồn (đã bỏ chú thích) để tìm lệnh mở tệp (`freopen`, `ifstream`, `ofstream`,
  `fstream`, `open(`, `assign(`, `fopen`) đi kèm tên tệp vào/ra của bài. Có thì tạo `<input_file>` trong thư mục cô lập của từng test
  và đọc kết quả từ `<output_file>`; không có thì bơm dữ liệu qua `stdin` và đọc `stdout`.
- `stdio`: luôn dùng `stdin`/`stdout`.
- `file`: luôn dùng tệp (nếu không tìm thấy tệp ra thì dùng `stdout` làm phương án dự phòng).

## Tự sinh test chặt (4 tầng)

1. Biên dịch code chuẩn, chạy trên `sample_inp`, đối chiếu `sample_out` bằng Token Checker. Sai sample thì dừng và báo lỗi chi tiết.
2. Phân tích cấu trúc `sample_inp` (`array`, `matrix`, `tree`, `graph`, `multi_test`, hoặc `auto`) rồi sinh:
   - `sample` (1 test): giữ nguyên.
   - `corner` (khoảng 25%): `N = 1`, `N = 2`, toàn 0, toàn số âm, tăng dần, giảm dần, bằng nhau; cây/đồ thị thì đường thẳng và hình sao.
   - `overflow` (khoảng 25%): giá trị chạm biên `10^9` và `max_val` (tới `10^18`).
   - `stress` (khoảng 45%): kích thước kịch trần `max_n`.
3. Chạy code chuẩn trên mọi test để thu output, lưu vào MariaDB (bảng `testcases`).

Số test, `max_n`, `max_val`, `min_val` đều là tham số nhập từ trang quản trị, không có hằng số gán cứng sĩ số hay chỉ tiêu.

Lưu ý: nếu bài cho phép giá trị 0 hoặc số âm thì khai báo `min_val` (ví dụ `-1000000000`); để trống thì hệ thống suy ra từ sample
(sample không có số âm thì không sinh test số âm).

## Sandbox

- Windows: Win32 Job Objects (`CreateJobObjectW`, `AssignProcessToJobObject`, `JOB_OBJECT_LIMIT_PROCESS_MEMORY`,
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`); thời gian CPU đo theo mili giây từ bộ đếm của job, tiến trình con luôn bị dọn sạch.
- Linux (CI `ubuntu-24.04`): `setrlimit` (CPU, AS, FSIZE) + process group + `wait4`.

Kết quả từng test: `AC`, `WA`, `TLE`, `MLE`, `RTE`; tổng bài: `AC`, `PARTIAL`, hoặc mã lỗi đầu tiên nếu 0 điểm; lỗi biên dịch là `CE`
(thông báo lưu ở `compile_log`).

## Biên dịch từ mã nguồn

```bash
cargo test                       # test đơn vị (cần g++ trong PATH)
cargo build --release            # Linux
cargo build --release            # Windows (MSVC), cho ra target\release\lcoj-judge.exe
cargo build --release --target x86_64-pc-windows-gnu   # cross-build từ Linux (cần gcc-mingw-w64-x86-64)
```

Quy trình CI `.github/workflows/ci-lcoj-e2e.yml` chạy kiểm thử toàn tuyến với MariaDB thật trên `ubuntu-24.04` và cross-build `.exe`.

## Giới hạn đã biết

- Phiếu bàn PDF dùng phông Helvetica có sẵn của PDF nên họ tên được in **không dấu**.
- Nạp Excel nhận biết dòng gộp ô theo đặc điểm (dòng chỉ có một ô có chữ), không đọc trực tiếp vùng gộp.
- Trên Linux, giới hạn bộ nhớ dùng `RLIMIT_AS` (bộ nhớ ảo); `MLE` được nhận diện qua mức dùng đỉnh hoặc thông báo `bad_alloc`/`MemoryError`.
- Dữ liệu test lớn cần `max_allowed_packet` của MariaDB đủ lớn (mặc định 16 MB là đủ cho từng test dưới vài MB).
