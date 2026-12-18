# Cổng vào cố định LCOJ-Judge (GitHub Pages + Firebase RTDB)

Thư mục này chứa trang tĩnh `index.html` giúp học sinh luôn truy cập vào **một đường link cố định duy nhất** trên GitHub Pages, kể cả khi giáo viên dùng Quick Tunnel miễn phí (`*.trycloudflare.com`) và không mua tên miền riêng.

## Thiết lập 1 lần (3 phút)

1. **Đẩy `index.html` lên GitHub Pages** (ví dụ repo `dttlc1/lcoj` → bật Settings → Pages → `https://dttlc1.github.io/lcoj/`).
2. **Cấu hình bảo mật Firebase Realtime Database Rules** bằng đúng nội dung tệp `firebase-rules.json`:
   - Học sinh chỉ có quyền **ĐỌC** nhánh `rooms/<room>/portal` (không thể sửa link, không thể ghi dữ liệu).
   - Chỉ máy chấm `lcoj-judge.exe` của giáo viên (dùng *Database Secret* lấy tại **Firebase Console → Project Settings → Service accounts → Database secrets**) mới có quyền ghi URL mới nhất.
3. **Nhập 4 ô trong trang Giáo viên (`/admin` → tab Máy chấm → Cổng vào cố định GitHub Pages + Firebase):**
   - **Firebase RTDB URL:** ví dụ `https://hsgthcs-876a9-default-rtdb.asia-southeast1.firebasedatabase.app`
   - **Mã phòng (Room):** ví dụ `hsg_thcs_2026`
   - **Firebase Auth Secret:** dán Database Secret (chỉ lưu cục bộ trong `lcoj.toml` trên máy giáo viên, không bao giờ xuất hiện trong link gửi học sinh).
   - **URL GitHub Pages Portal:** ví dụ `https://dttlc1.github.io/lcoj/`
4. **Bấm Lưu & Chuyển sang Online:**
   - Giáo viên gửi đúng **Link cổng cố định** (hoặc mã QR) cho học sinh dùng xuyên suốt cả năm.
   - Hễ giáo viên **đóng cửa sổ terminal `lcoj-judge.exe`**, tunnel bị đóng ngay lập tức và cổng GitHub Pages tự chuyển sang thông báo *"Phòng thi đang đóng"*.
