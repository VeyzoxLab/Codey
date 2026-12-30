# Đồng bộ Codey

Khi đã cấu hình Supabase, mở **Cài đặt → Tài khoản**. Bạn có thể đăng nhập bằng email, Google hoặc GitHub. Mỗi tài khoản mới trên máy bắt đầu với cả hai tùy chọn đồng bộ tắt. Codey nhớ các lựa chọn này theo dự án Supabase và người dùng.

| Lựa chọn | Dữ liệu được đồng bộ |
| --- | --- |
| Cá nhân hóa | Tên, địa chỉ ảnh đại diện, chỉ dẫn AI, ngôn ngữ trả lời, phong cách, giao diện, phím gửi, hiển thị nhật ký và bảng làm việc, thông báo |
| Việc cần làm | Tiêu đề, dự án, hạn, mức ưu tiên, trạng thái, ghi chú, việc con và dấu xóa |

Codey giữ lịch sử chat, nháp, hàng đợi, tài khoản AI, khóa API, quyền Agent, cấu hình subagent, kết nối ứng dụng và thư mục làm việc trên máy. Hồ sơ đồng bộ không thay thế tài khoản người dùng Windows. Những người cùng dùng một thư mục dữ liệu Codey vẫn có thể thấy nội dung lưu chung trên máy.

## Chuyển tài khoản

Khi đăng xuất, Codey trở về danh sách việc và cài đặt cá nhân hóa ngoại tuyến. Khi đăng nhập lại, Codey mở vùng dữ liệu của đúng tài khoản. Để đưa việc hoặc cài đặt ngoại tuyến vào tài khoản đang mở, chọn **Sao chép từ máy**, chọn từng nhóm và xác nhận địa chỉ email đích. Thao tác này bỏ qua việc mẫu, bản ghi đã xóa và ID việc đã có trong tài khoản. Bản gốc ngoại tuyến vẫn được giữ.

Khi nâng cấp từ bản 0.3, Codey yêu cầu đăng nhập lại vì phiên cũ chưa gắn với dự án và mã phiên mới. Dữ liệu cũ vẫn nằm ở vùng ngoại tuyến. Nếu trước đây từng dùng chung thư mục dữ liệu cho nhiều tài khoản, hãy kiểm tra nội dung ngoại tuyến trước khi sao chép. Bản cập nhật không xóa dữ liệu đã gửi lên dịch vụ trước đây.

## Đồng bộ và xung đột

Bản cộng đồng (`npm run release`) mặc định dùng SQLite trên máy. Khi thiếu cấu hình hợp lệ, Codey ẩn các nút đăng nhập và từ chối yêu cầu đồng bộ. Các tính năng ngoại tuyến vẫn hoạt động.

1. Tạo dự án Supabase. Với cơ sở dữ liệu trống, chạy [migration cho Codey](../supabase/migrations/20261230000000_codey_sync.sql) trong SQL Editor. Với dự án có dữ liệu, hãy so sánh lược đồ và chính sách hiện có trước khi thay đổi.
2. Sao chép [.env.example](../.env.example) vào `%LOCALAPPDATA%\Codey\.env` trên Windows. Nếu đã đặt `CODEY_HOME`, dùng tệp `.env` trong thư mục đó. Codey chỉ đọc tệp này khi khởi động và không tìm cấu hình trong thư mục mã nguồn đang mở.
3. Điền URL gốc HTTPS và [publishable key](https://supabase.com/docs/guides/api/api-keys) của cùng một dự án. Không dùng khóa `service_role` hoặc `sb_secret_`. HTTP chỉ được phép ở địa chỉ loopback để kiểm thử cục bộ.

~~~dotenv
CODEY_SUPABASE_URL=https://your-project.supabase.co
CODEY_SUPABASE_KEY=sb_publishable_replace_me
~~~

4. Nếu cần Google hoặc GitHub, bật nhà cung cấp trong Supabase Auth và cho phép [URL chuyển hướng](https://supabase.com/docs/guides/auth/redirect-urls) `http://127.0.0.1:*/callback/**`. Codey mở cổng loopback tạm thời cho từng lần đăng nhập.
5. Mở lại Codey, đăng nhập và bật riêng từng nhóm dữ liệu muốn đồng bộ.

Codey ưu tiên cặp biến môi trường của tiến trình, tiếp theo là tệp `.env` trong thư mục dữ liệu, cuối cùng là cấu hình nhúng của bản chính thức. Mỗi nguồn phải cung cấp đủ cả hai giá trị. Một nguồn ưu tiên cao hơn bị thiếu hoặc sai giá trị sẽ tắt đồng bộ. Tệp `.env` dùng mỗi dòng một cặp `TÊN=giá_trị`, có thể thêm dòng chú thích bắt đầu bằng `#`.

Khi tạm thiếu cấu hình hoặc đổi dự án, Codey chuyển sang hồ sơ ngoại tuyến. Cấu hình lại URL cũ và mở lại ứng dụng sẽ khôi phục phiên đã lưu nếu phiên vẫn hợp lệ và chưa bị thay thế bởi lần đăng nhập mới. Để dùng nhiều dự án độc lập, hãy đặt `CODEY_HOME` riêng cho từng dự án.

## Bản phát hành chính thức

Sao chép [.env.example](../.env.example) thành `.env.official` ở thư mục gốc của mã nguồn, điền hai giá trị rồi chạy `npm run release:official`. Lệnh này nhúng cặp cấu hình công khai vào tệp thực thi. Người dùng có thể đọc được các giá trị này. Git và script đóng gói bỏ qua tệp `.env.official`. Community dùng `target/release/codey.exe`. Official dùng `target/official/release/codey.exe`. Khi chạy qua npm, mỗi bản dùng hồ sơ riêng trong `.codey-home/` và bỏ qua các biến Supabase của shell. Khi mở trực tiếp, ứng dụng tuân theo thứ tự cấu hình ở trên.

## Kiểm tra phân quyền

Migration bật [Row Level Security](https://supabase.com/docs/guides/database/postgres/row-level-security) cho `user_profiles` và `user_tasks`. Vai trò `authenticated` được đọc, thêm, cập nhật bản ghi của chính mình theo `auth.uid()`. Codey lưu dấu xóa thay vì xóa trực tiếp. Hãy kiểm tra bằng hai tài khoản thử và một phiên chưa đăng nhập trước khi mở dịch vụ.

Bài kiểm thử `node --test tests/cloud.mjs` trên Windows khởi động bản phát hành với thư mục tạm và máy chủ vòng lặp. Bài thử mô phỏng hành vi [PostgREST](https://docs.postgrest.org/en/stable/references/api/tables_views.html#bulk-insert). Để xác nhận phân quyền trên dự án riêng, kiểm tra thêm với hai tài khoản thử trên chính dự án đó.
