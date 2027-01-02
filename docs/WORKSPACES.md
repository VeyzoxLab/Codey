# Dự án và môi trường chạy lệnh

## Tổ chức công việc

Mỗi dự án giữ một danh sách việc, các hội thoại và một thư mục tùy chọn trên máy. Trong dự án, `/todo` thêm việc vào danh sách chung, còn `/today` chỉ hiển thị việc đến hạn hoặc quá hạn. Nút **Việc cần làm** ở trong dự án mở bảng riêng. Nút cùng tên ở thanh điều hướng chính mở bảng cá nhân.

Thay đổi thư mục trong dự án áp dụng cho mọi chat thuộc dự án. Hãy dừng lượt đang chạy trước khi đổi. Khi chuyển chat ra ngoài, Codey gỡ thư mục và giữ lịch sử tin nhắn. Di chuyển chat không chuyển việc hay sao chép tệp. Khi xóa dự án, các lịch của dự án cũng bị xóa. Lệnh đã khởi chạy có thể vẫn đang chạy, hãy kiểm tra **Monitor** trước khi xóa.

## Sao lưu

Trong phần dữ liệu của Cài đặt, tệp JSON xuất ra bao gồm dự án, việc và hội thoại. Khi nhập, Codey giữ các mục đã có cùng ID, khôi phục liên kết giữa các việc trong cùng dự án và để trống thư mục của các dự án và chat mới nhập. Chọn lại thư mục trước khi chạy lệnh. Tệp sao lưu chứa nội dung trò chuyện ở dạng văn bản, hãy lưu riêng tư.

## Windows

Codey tạo [AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-for-legacy-applications-) với SID mới cho từng lệnh. Mặc định tiến trình không được cấp quyền mạng. [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) quản lý nhóm tiến trình. Nếu không thể tạo môi trường này, Codey trả lỗi. Turbo chỉ thay đổi bước duyệt.

| Thành phần | Phạm vi |
| --- | --- |
| PowerShell, verify_changes, job nền, lịch chạy lệnh | Codey cấp quyền đọc, ghi, thực thi và xóa nội dung trong thư mục đã chọn. PowerShell mở ổ tạm `Codey:\`. Chương trình con dùng đường dẫn thật. |
| MCP stdio | Không cấp quyền riêng cho thư mục dự án. Dùng đường dẫn đến tệp .exe mà AppContainer có thể đọc và thực thi. Ví dụ, chỉ định node.exe rồi truyền đường dẫn script trong đối số. |
| Hook PreToolUse | Chạy riêng, không được cấp thư mục dự án. Nhận dữ liệu công cụ trên stdin. |
| Trình duyệt, MCP HTTP, Git tích hợp, Codex CLI, nhà cung cấp AI | Nằm ngoài trình khởi chạy này. Kiểm tra quyền và dữ liệu gửi đi riêng. |

Chọn thư mục dự án hẹp, tránh đặt khóa, hồ sơ Codey hoặc dữ liệu cá nhân trong đó. Shell có thể đọc các tệp trong dự án mà công cụ đọc tệp tích hợp bỏ qua. Quyền có sẵn của Windows đối với tệp hệ thống, ứng dụng và tài nguyên chia sẻ vẫn áp dụng. Trong repo Git, Codey chụp baseline trước `run_command`/`verify_changes` và ghi thay đổi tệp tracked hoặc tệp mới tạo vào lịch sử hoàn tác; tệp untracked có từ trước được bỏ qua để tránh mất dữ liệu. Không dùng thư mục gốc của ổ đĩa.

Thư mục cần hỗ trợ ACL Windows. Codey thêm một mục quyền tạm thời có kế thừa rồi thu hồi khi tiến trình kết thúc. Thư mục lớn có thể mất thời gian cập nhật. Nếu ứng dụng bị buộc đóng, hồ sơ AppContainer và mục quyền dành cho SID cũ có thể còn trên máy. Phiên mới dùng SID mới. SDK cần ghi cache ngoài dự án hoặc không kế thừa ACL vẫn có thể gặp lỗi. Nếu thư mục SDK do quản trị viên sở hữu và Codey không thể điều chỉnh ACL, lệnh chỉ có quyền sẵn có của AppContainer. Node chạy với `--preserve-symlinks` và `--preserve-symlinks-main` để tránh truy vấn từng thư mục cha.

Trên Linux, lệnh workspace dùng `bwrap` (bubblewrap) để bind thư mục dự án, ẩn mạng trừ khi lệnh được duyệt và bind hệ thống ở chế độ chỉ đọc. Trên macOS, Codey dùng Seatbelt (`sandbox-exec`) với hồ sơ chỉ cho ghi trong thư mục dự án/tạm và chặn mạng khi chưa duyệt. Nếu hệ thống thiếu công cụ sandbox, Codey quay lại chạy bằng quyền người dùng hiện tại; biến `CODEY_SANDBOX` cho biết cơ chế đang dùng (`bwrap` hoặc `seatbelt`). Khóa API trên macOS/Linux được lưu trong Keychain (`security`) hoặc libsecret (`secret-tool`), không nằm trong SQLite.

## Xin quyền cho một lệnh

Trên Windows, agent có thể thêm các trường sau vào `run_command`, `verify_changes` hoặc `start_background_job`.

- `network: true` xin [Internet Client](https://learn.microsoft.com/en-us/windows/win32/secauthz/capability-sid-constants) để kết nối Internet ra ngoài. Quyền này áp dụng cho cả nhóm tiến trình, không giới hạn theo tên miền ghi trong lý do. Lệnh có thể gửi dữ liệu dự án ra ngoài. Codey không thêm quyền máy chủ, mạng riêng hay ngoại lệ loopback.
- `sdk_path` là đường dẫn tuyệt đối đến một thư mục SDK riêng trên ổ cục bộ. Codey xin đọc và chạy nội dung bên trong, rồi truyền đường dẫn qua `$env:CODEY_SDK`. Chọn đúng thư mục cần dùng. Tránh cấp thư mục có khóa, hồ sơ đăng nhập hoặc dữ liệu riêng.
- `justification` bắt buộc khi xin một trong hai quyền. Agent cần ghi lý do, đích kết nối hoặc SDK cần dùng.

Ví dụ với SDK chứa `factor.cjs` và chương trình Node trong workspace.

```js
return codemode.verify_changes({
  command: "node answer.cjs",
  sdk_path: "D:\\SDKs\\math",
  justification: "Đọc factor.cjs để kiểm tra kết quả tính toán."
})
```

Duyệt một lần áp dụng đến khi lệnh hoặc job kết thúc. Turbo vẫn hỏi. Từ chối sẽ dừng lần gọi đó. Lệnh theo lịch, hook và MCP stdio không kế thừa quyền. Hook vẫn có thể chặn lệnh đã được duyệt.

## Vault cục bộ

Vault lưu secret theo từng cuộc trò chuyện hoặc theo cả dự án. Mở tab **Vault** ở bảng bên phải hoặc gõ `/vault` để thêm tên biến, giá trị và ghi chú. Giá trị được mã hóa bằng Windows DPAPI hoặc Keychain/`secret-tool`, không trả lại cho giao diện, model, bản xuất JSON hay đồng bộ Supabase. Ô nhập dùng kiểu mật khẩu và xóa sau khi lưu. Lưu cùng tên trong cùng phạm vi sẽ thay secret; bỏ trống giá trị để chỉ cập nhật ghi chú.

Agent chỉ thấy tên biến qua `vault_list` và có thể đưa biến vào tiến trình con bằng `vault_inject` (hoặc trường `vault` của `run_command`, `verify_changes`, `start_background_job`). Giá trị chỉ truyền qua biến môi trường (`$env:NAME` trên PowerShell, `$NAME` trên sh); mọi giá trị vault nhìn thấy được đều bị thay bằng `[vault:NAME]` trong kết quả công cụ, approval, log, artifact và kết quả lệnh nền, kể cả khi output bị cắt ngắn. Mỗi lần inject đều cần duyệt kể cả ở Auto Review/Turbo và bỏ qua quy tắc **Luôn cho phép**. Tên biến theo mẫu `[A-Za-z_][A-Za-z0-9_]*`, tối đa 64 ký tự và không dùng biến điều khiển/sandbox như `PATH`, `NODE_OPTIONS`, `CODEY_*`; giá trị từ 4 byte đến 16 KiB. Biến phạm vi thread ghi đè biến dự án cùng tên. Xóa dự án sẽ xóa vault dự án; xóa chat sẽ xóa vault của chat đó. Vault không có trong sao lưu JSON hay đồng bộ đám mây.

## Quy tắc Luôn cho phép, Git và ứng dụng ngoài

Trong hộp duyệt, **Luôn cho phép** lưu một quy tắc vào `approvalRules` cho `run_command`/`verify_changes` (khớp chính xác lệnh hoặc tiền tố kết thúc bằng `*`) và `write_file`/`edit_file`/`apply_patch` (glob đường dẫn: `*` trong một thư mục, `**` qua nhiều cấp). Quy tắc chỉ bỏ bước hỏi cho công cụ cục bộ trong chế độ cho phép; quyền mạng/SDK bổ sung, công cụ MCP và mọi thao tác ghi của ứng dụng ngoài (GitHub/Linear) vẫn luôn cần duyệt. Quản lý/xóa quy tắc trong **Cài đặt → Agent**. `git_branch` và `git_commit` thao tác trên nhánh/commit trong thư mục hiện tại và luôn nhạy cảm trong Auto Review. GitHub hỗ trợ tạo pull request, bình luận và cập nhật/đóng issue; Linear hỗ trợ bình luận và cập nhật tiêu đề/mô tả; mọi thao tác ghi này đều buộc duyệt kể cả ở Turbo.

## Subagent và Orchestrator

Agent chính, subagent và Executor dùng cùng chính sách duyệt hiện tại. Trong Auto Review, các thao tác thường như sửa mã nguồn và chạy kiểm thử được tự duyệt. Tệp cấu hình nhạy cảm, lệnh rủi ro và yêu cầu thêm quyền vẫn cần duyệt. Subagent chỉ đọc vẫn không được sửa tệp hoặc chạy lệnh.

- Trong menu model, chọn **Tạo subagent** hoặc dùng `/subagent`. Đặt tên, chọn tài khoản và model. Mặc định subagent chỉ đọc. Sau khi tạo, gửi nhiệm vụ trong tin nhắn kế tiếp. Tạo subagent chưa gọi model để sinh câu trả lời.
- Agent chính có thể gọi `create_subagent` rồi dùng ID được trả về trong `invoke_subagent` hoặc `parallel_subagents`. `create_subagent` nhận tùy chọn `account`, `model`, `effort` để ghim model riêng và `task_id` để gắn việc dự án; khi chạy, việc chuyển sang `doing` và nhận kết quả subagent trong `subagentResult`. ID tạo mới dùng trong lượt hiện tại. Các lượt chạy dở có thể tiếp tục từ lịch sử đã lưu trong đúng chat và workspace (trừ lượt cách ly worktree). Cấu hình vai trò cũ không còn được áp dụng.
- Đặt `isolation: "worktree"` cho subagent có quyền ghi trong chế độ Agent để chạy cách ly trong Git worktree tạm. Thư mục dự án phải là gốc repo Git. Codey chép các thay đổi đang có và tệp untracked (tối đa 512 tệp/32 MiB, bỏ qua tệp được bảo vệ và tên không biểu diễn được) sang worktree rồi lấy trạng thái đó làm mốc. Bản vá `.patch` chỉ chứa phần thay đổi sau mốc này, kể cả phần subagent đã commit. Codey xóa worktree khi không có thay đổi hoặc đã lưu bản vá thành công. Nếu bản vá vượt 8 MiB hoặc không lưu được, Codey báo lỗi và hiển thị đường dẫn worktree để bạn khôi phục. Thay đổi trong worktree không tự áp dụng vào workspace chính.
- Chọn **Orchestrator** hoặc `/orchestrator` để đặt cặp model cho cuộc trò chuyện. Trong **Công cụ → Cài đặt Orchestrator**, lưu lựa chọn mặc định. Model điều phối lập kế hoạch và duyệt kết quả ở chế độ chỉ đọc. Model thực thi làm việc theo quyền hiện tại. Chế độ Plan giữ cả hai ở quyền chỉ đọc. Chọn model đơn hoặc nhấn × trên ô chat để thoát. Trong cả ba stage Plan/Execute/Review, planner và executor đều được gọi tối đa 4 helper subagent mỗi stage qua `create_subagent`/`invoke_subagent`/`parallel_subagents`; đây là lớp lá nên helper không gọi thêm subagent, helper của planner chỉ đọc, còn helper của executor theo quyền và chính sách duyệt hiện tại. Tất cả dùng chung ngân sách phiên và xuất hiện trong bảng Subagents.
- Hai tài khoản có thể thuộc các nhà cung cấp khác nhau. Cả hai nhận ngữ cảnh hội thoại và tệp đính kèm. Báo cáo lập kế hoạch và thực thi được chuyển sang bước sau. Mức suy luận áp dụng riêng cho từng model nếu nhà cung cấp hỗ trợ.

## Skill của dự án

Đặt tệp `SKILL.md` trong `.codey/skills/<id>/` hoặc `.agents/skills/<id>/` (hoặc tệp `<id>.md`). Phần frontmatter tùy chọn hỗ trợ `name`, `vi` và `description`; phần còn lại là hướng dẫn. Mã skill chỉ gồm chữ thường, số, `-`, `_`, tối đa 40 ký tự, mỗi tệp tối đa 1 MiB. Skill tích hợp luôn thắng khi trùng mã. Skill dự án không cấp quyền mới; mọi thao tác vẫn qua bước duyệt. Agent đọc bằng `read_skill` hoặc mở trực tiếp bằng `/skill <id>`.

## Quy tắc theo thư mục, tìm kiếm và sửa nhiều tệp

Codey nạp `AGENTS.md`, `CODEY.md` và `.codey/rules.md` ở gốc dự án cùng các thư mục con (tối đa 3 cấp, 12 tệp, tổng 14 KB, bỏ qua `node_modules`, `target`, `dist`, `build`...). `read_rules` với `path` chỉ trả quy tắc của các thư mục cha của đường dẫn đó. `search_files` và `list_files` tôn trọng `.gitignore` gốc/lồng nhau (kể cả `!` negation và mẫu thư mục); dùng `include_ignored: true` để bỏ qua giới hạn này. Công cụ `apply_patch` nhận khối `*** Begin Patch ... *** End Patch` với `Add File`, `Update File` (`@@` cùng dòng ngữ cảnh, `-`, `+`) và `Delete File`, kiểm tra toàn bộ tệp trước khi ghi, lưu lịch sử hoàn tác và tự khôi phục tệp trước nếu tệp sau lỗi. Khi bật `lspEnabled` (hoặc khai báo `lspServers`), chẩn đoán LSP được đính vào kết quả sau mỗi lần sửa tệp; `lspTimeoutMs` mặc định 4000.

## Hook tùy chọn

Đặt biến môi trường `CODEY_PRE_TOOL_USE` thành đường dẫn tuyệt đối tới tệp PowerShell UTF-8 do bạn quản lý bên ngoài dự án, tối đa 8 KiB, rồi mở lại Codey. Không cần tệp cấu hình trong repo. Ví dụ sau từ chối một số lệnh theo tên chương trình.

```powershell
if ($eventData.tool -in @('run_command','start_background_job','verify_changes') -and
    $eventData.args.command -match '^\s*aws(\.exe)?(\s|$)') {
    exit 2
}
exit 0
```

Hook nhận `tool`, `args`, `thread`, `workspace`, `projectId`, `subagent`, `approval` và `event`. Mã thoát khác 0, lỗi khởi chạy hoặc quá 5 giây đều chặn công cụ. Không đưa đối số vào mã thực thi. Ví dụ chỉ minh họa cách kiểm tra chuỗi, không phân tích cú pháp PowerShell.

Hook chạy trong `Session::dispatch` sau Rattle và bước duyệt cho công cụ của agent, kể cả công cụ con gọi qua Code Mode hoặc subagent. Thao tác trực tiếp trên giao diện, lệnh cục bộ `/todo`, điều phối subagent và từng lần kích hoạt lịch đã lưu không qua hook này. Có thể chặn công cụ tạo lịch ngay từ đầu.

## Kiểm tra kết nối và lập trình

Máy khách HTTP của luồng mô hình dùng 12 giây để kết nối và 90 giây chờ dữ liệu tiếp theo. Khi kết nối bị ngắt, hết thời gian chờ, hoặc máy chủ trả 408, 429 hay 5xx, Codey thử lại tối đa hai lần (0,5/1,5 giây, hoặc theo `Retry-After` nếu có, tối đa 60 giây). Mô hình nhận văn bản dang dở và lịch sử công cụ. Codey loại tiền tố trùng hoàn toàn và bỏ các lệnh chưa nhận đủ. Đây là yêu cầu tiếp tục gửi cho mô hình. Nhà cung cấp có thể diễn đạt lại nội dung hoặc tính phí cho lần gửi mới. Nếu cấu hình `fallbackAccount` (và tùy chọn `fallbackModel`), Codey chuyển sang tài khoản dự phòng một lần khi nhà cung cấp chính trả 429/hết hạn mức sau các lần thử lại. Ngân sách `chatTokenBudget`/`chatCostBudgetUsd` và `projectTokenBudget`/`projectCostBudgetUsd` được kiểm tra cộng dồn theo dữ liệu `usage_log` trước mỗi lượt.

Chạy `npm test` và `npm run test:ui` trên Windows. Để kiểm tra riêng luồng dài sau khi build bản Community, chạy trong PowerShell.

```powershell
$env:CODEY_TEST_LONG_STREAM = '1'
node --test tests/e2e.mjs
Remove-Item Env:CODEY_TEST_LONG_STREAM
```

Các ca sau dùng máy chủ mô phỏng trên loopback. Không cần khóa dịch vụ bên ngoài.

| Tình huống | Tiêu chí đạt |
| --- | --- |
| Stream 195 giây, gửi dữ liệu mỗi 15 giây | Nhận đủ 13 đoạn và kết thúc mà không thử lại |
| Dừng gửi sau đoạn đầu | Kết nối lại một lần và giữ nguyên đoạn đầu |
| 503 rồi ngắt giữa lệnh công cụ | Hai lần thử lại, chỉ tạo một việc, không lặp tiền tố tiếng Việt |
| HTTP 401 hoặc 503 liên tục | Dừng sau lần gửi thứ nhất hoặc thứ ba tương ứng |
| Hai chat trong một dự án | Chat đầu tạo answer.js, chat sau chạy Node xác nhận kết quả 42 |
