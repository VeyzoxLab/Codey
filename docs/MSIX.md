# Đóng gói Codey cho Microsoft Store

Codey dùng Windows SDK MakeAppx để tạo MSIX x64. Cần Windows 10 từ build 19041 hoặc Windows 11, Windows PowerShell, [Windows SDK](https://developer.microsoft.com/windows/downloads/windows-sdk/) có MakeAppx x64 và [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Xem [README](../README.md#development) để chuẩn bị môi trường biên dịch.

## Kiểm thử Community

```powershell
npm run installer
npm run test:msix
```

Bộ cài nằm ở `release/community/Codey-Windows-x64.msix`. Định danh thử nghiệm là `Codey.Community`. Lệnh kiểm thử so sánh SHA-256, manifest, tệp thực thi, kích thước biểu tượng và nội dung gói mã nguồn. Sau đó lệnh mở WebView2 ẩn từ tệp EXE giải nén với hồ sơ tạm riêng. Bước này không cài ứng dụng hay thay đổi kho chứng chỉ.

Gói mặc định chưa ký. Dùng `npm run desktop` để thử Community với hồ sơ riêng. Nếu cần kiểm tra cài đặt bằng App Installer, hãy ký một bản sao bằng chứng chỉ thử nghiệm có Subject trùng Publisher trên máy thử nghiệm tin cậy. Xem [chính sách ký](CODE_SIGNING.md).

## Chuẩn bị bản Official

1. [Đăng ký tài khoản nhà phát triển](https://storedeveloper.microsoft.com/) và hoàn tất xác minh. [Hướng dẫn chọn loại tài khoản](https://learn.microsoft.com/windows/apps/publish/prepare-developer-account) giải thích khi nào nên chọn Individual hoặc Company.
2. Trong Partner Center, tạo sản phẩm Windows theo luồng MSIX, đặt trước tên hiển thị, sau đó mở **Product management → Product identity**.
3. Nếu chưa có `installer/store.local.json`, sao chép [mẫu](../installer/store.example.json) vào đó. Điền thông tin bên dưới và giữ nguyên chữ hoa, dấu câu, khoảng trắng nội bộ. Không cần mật khẩu hay khóa ký.

| Khóa JSON | Giá trị |
| --- | --- |
| `Name` | Package/Identity/Name, khác với Store ID và Package Family Name |
| `Publisher` | Package/Identity/Publisher, gồm cả tiền tố `CN=` |
| `PublisherDisplayName` | Package/Properties/PublisherDisplayName |
| `DisplayName` | Tên ứng dụng đã đặt trước, mặc định là Codey nếu tên đó được chấp nhận |

4. Chuẩn bị [cấu hình Supabase Official](SYNC.md) trong `.env.official`. Chỉ dùng URL HTTPS và khóa publishable dành cho ứng dụng khách.
5. Khi chuẩn bị phát hành, chạy các lệnh sau ở thư mục gốc.

```powershell
npm run installer:official
powershell.exe -NoProfile -File tests/msix.ps1 -Variant official
```

Gói để nộp là `release/official/Codey-Windows-x64.msix`. Không gửi gói Community, ZIP mã nguồn hay tệp cấu hình. Microsoft Store ký MSIX khi phân phối. Các tệp ZIP và EXE độc lập không có chữ ký đó. Quy trình build không gửi ứng dụng lên Store.

## Trước khi gửi

- Phiên bản gói là `(major + 1).minor.patch.revision`, trong đó `revision` là phần thứ tư của `VERSION` (mặc định 0 nếu chỉ có 3 phần). Ví dụ ứng dụng `0.4.2` tương ứng MSIX `1.4.2.0`; ứng dụng `0.4.2.1` tương ứng MSIX `1.4.2.1`. Giữ quy tắc này qua các phiên bản, kể cả sau khi ứng dụng đạt 1.0. Tăng phiên bản ứng dụng trong `VERSION` trước mỗi lần gửi bản cập nhật. Xem [quy tắc của Store](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements).
- Ứng dụng Win32 khai báo [runFullTrust](https://learn.microsoft.com/windows/apps/package-and-deploy/app-capability-declarations). Chuẩn bị giải thích cho bộ phận xét duyệt nếu được hỏi. Nội dung gợi ý bằng tiếng Anh nằm bên dưới.
- Kiểm tra và công bố [chính sách quyền riêng tư](PRIVACY.md) ở URL công khai. Chuẩn bị ảnh chụp, mô tả, nhóm tuổi, thông tin hỗ trợ và hướng dẫn kiểm thử cho bên xét duyệt. Xem [danh mục kiểm tra MSIX](https://learn.microsoft.com/en-us/windows/apps/publish/store-readiness-checklist).
- Kiểm tra khởi chạy từ Start, đọc và ghi workspace, WebView2, đăng nhập, cập nhật và gỡ cài đặt trên máy thử. Sao lưu hồ sơ trước khi chuyển đổi. Windows quản lý MSI cũ và MSIX mới độc lập nên chúng có thể cùng xuất hiện trong Start. Bản MSIX không tự gỡ bản MSI.
- Đối với GitHub Actions, đặt biến kho mã `CODEY_STORE_IDENTITY` bằng nội dung JSON cùng các biến `CODEY_SUPABASE_URL` và `CODEY_SUPABASE_KEY`. JSON từ biến môi trường có ưu tiên cao hơn tệp cục bộ. Chạy **Official Windows MSIX candidate** từ tag khớp phiên bản trong `VERSION`. Workflow lưu gói để người phát hành kiểm tra.

### Gợi ý giải trình quyền

Codey is a Win32 desktop coding assistant. It uses WebView2, reads and edits projects chosen by the user, and launches development tools such as Git and PowerShell. It runs under the signed-in user's account. Codey's Windows shell launcher uses AppContainer and a job object. Requests for additional Internet or SDK access require approval for each command. The app also supports optional AI providers and developer integrations.
