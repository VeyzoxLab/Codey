# Kiến trúc Codey

## Một lượt chạy

[Rust](../src/main.rs) khởi động Tokio và [Axum](../src/server.rs) trên `127.0.0.1`. [build.rs](../build.rs) nhúng nội dung `dist/` vào tệp thực thi. Trên Windows, Tao và Wry mở giao diện React trong WebView. Chế độ `--web` dùng cùng máy chủ và API.

[ui/api.ts](../ui/api.ts) gửi JSON đến `POST /api` với trường `op`. Máy chủ kiểm tra `Host`, `Origin` nếu có và mã phiên `x-codey` lấy từ HTML. Đây là giao diện nội bộ dành cho máy cục bộ. Giới hạn thân yêu cầu là 24 MiB.

| Thao tác | Hợp đồng |
| --- | --- |
| `load` | Trả về `projects`, `projectTasks`, `tasks`, `threads`, `drafts`, `accounts`, `apps`, `settings`, `cloud` và `home`. |
| `load` với `summary: true` | Giao diện chỉ nhận tiêu đề và metadata từ bảng `thread_headers`. SQLite tạo chỉ mục lần đầu và cập nhật cùng giao dịch ghi, đổi dự án hoặc xóa chat. Bản tóm tắt có `unloaded: true` và không thể ghi đè lịch sử. |
| `thread_get`, `thread_search` | Tải đầy đủ một chat theo `id` khi mở hoặc sao lưu. Giao diện hiển thị 60 tin gần nhất và cho xem thêm từng nhóm 60 tin. Tìm kiếm nội dung theo `query` trả về ID, bỏ qua nhật ký công cụ. |
| `usage_stats` | `range: "all"` trả đủ các ngày có dữ liệu. Các nhóm xếp hạng và nhật ký gần nhất vẫn giới hạn số dòng. Trong Monitor, đặt đơn giá USD cho một triệu token input, cached và output theo đúng cặp provider/model. Giá tùy chỉnh áp dụng cho lượt mới, lưu cục bộ trong `settings.modelPricing`. |
| `save`, `delete` | Truyền `kind` cùng `item` để ghi cả bản ghi, hoặc `id` để xóa. |
| `models`, `login`, `login_status`, `connect`, `issues`, `folder` | Liệt kê mô hình, đăng nhập Codex, kiểm tra và lưu kết nối, đọc issue hoặc chọn thư mục. |
| `workspace` | Đọc, tìm hoặc liệt kê tệp theo thao tác trực tiếp từ giao diện. |
| `changes`, `change`, `undo` | Liệt kê các lần ghi trong thư mục đang mở, xem trước/sau và khôi phục theo ID. |
| `run` | Nhận `mode`, `account`, `model`, `scope` và `messages`. Model tùy chọn được kiểm tra trên bản sao của tài khoản. Truyền `script` để chạy JavaScript trực tiếp, bỏ qua mô hình. |
| `approve` | Nhận `id` của yêu cầu đang chờ và `allow` kiểu boolean. |

`run` trả về NDJSON, mỗi dòng là một đối tượng có trường `event`. Giao diện ghép các đoạn `text`, ghi nhật ký `tool`, cập nhật Todo từ `task`, xếp `approval` theo ID và gỡ từng mục khi có `approval_end` và đọc `result` khi chạy script. Máy chủ phát `error` khi gặp lỗi và kết thúc bằng `end`. Đóng luồng sẽ hủy lượt chạy. Các thao tác đã thực hiện vẫn có hiệu lực.

Khi có `activity: true`, máy chủ gửi thêm `round`, `start` và `change`. [Bộ điều phối phiên](../ui/runs.ts) dùng một AbortController cho mỗi chat và một cho Code Mode. Các thao tác ghi SQLite của cùng một bản ghi chạy tuần tự. Tin trả lời được lưu tạm khoảng 2 giây một lần khi có thay đổi. Tin đang chờ và bản nháp nằm trong `drafts`. Khi khởi động lại, hàng đợi luôn tạm dừng cho đến khi người dùng chủ động tiếp tục.

[Thinking](../ui/thinking.tsx) dùng các khung hình độ sáng cho 49 đèn và 8 chữ cái. Web Animations API thay đổi độ mờ, dừng khi phần tử ra khỏi vùng nhìn, trang bị ẩn hoặc bật giảm chuyển động. Luồng văn bản thay thế hiệu ứng ngay khi có nội dung. Phiên đang xin quyền chuyển sang giao diện duyệt riêng.

## Agent và quyền thực thi

[agent.rs](../src/agent.rs) lập danh mục công cụ theo chế độ, thư mục đã chọn, ứng dụng đang bật và `settings.disabled`. Mỗi mô tả gồm `name`, `description`, `inputSchema`. [providers::complete](../src/providers.rs) và [codex::complete](../src/codex.rs) cùng trả về `Reply { text, calls, message }`. Mỗi `Call` mang ID, tên và tham số JSON. Agent chạy lần lượt từng lệnh, ghép kết quả theo ID và gửi lại cho mô hình. Dữ liệu riêng của giao thức trong `message` chỉ tồn tại trong lượt chạy đó.

| Thao tác do mô hình hoặc script yêu cầu | Chat | Lập kế hoạch | Agent và Code Mode |
| --- | --- | --- | --- |
| Đọc Todo | Chặn | Cho phép | Cho phép |
| Đọc tệp và Git | Chặn | Theo chính sách đọc | Theo chính sách đọc |
| Đọc issue | Chặn | Theo chính sách | Theo chính sách |
| Sửa tệp | Chặn | Chặn | Theo chính sách |
| Sửa Todo, chạy lệnh, gọi MCP | Chặn | Chặn | Theo chính sách |

`Session::dispatch` dùng cùng chính sách cho lệnh trực tiếp và lệnh qua Code Mode. Mỗi yêu cầu duyệt có ID dùng một lần, hết hạn sau 300 giây. Trước khi gọi dịch vụ ngoài, agent kiểm tra bản ghi kết nối còn khớp với lúc lập danh mục. Lệnh cục bộ do người dùng nhập như `/todo` và `/today` đi qua nhánh `offline`, kiểm tra chế độ và công cụ đang bật, không gọi mô hình.

[workspace.rs](../src/workspace.rs) kiểm tra đường dẫn tương đối, loại liên kết và một số tên tệp nhạy cảm. Trên Windows, [trình khởi chạy](../src/sandbox/windows.rs) tạo AppContainer riêng cho mỗi lệnh shell hoặc MCP stdio. Ngoài Windows, lệnh shell dùng bubblewrap (Linux) hoặc Seatbelt `sandbox-exec` (macOS) khi có sẵn, gắn thư mục dự án và chặn mạng trừ khi được duyệt; nếu thiếu công cụ, tiến trình chạy bằng quyền người dùng hiện tại. Xem [phạm vi bảo vệ và hook](WORKSPACES.md).

Bên cạnh các công cụ đọc Git (`git_status`, `git_diff`, `git_log`), `git_branch` và `git_commit` tạo nhánh và commit trong thư mục hiện tại. `git_commit` chỉ stage/commit các đường dẫn an toàn mà công cụ đọc có thể thấy (bỏ qua tệp được bảo vệ như `.env`, khóa, chứng chỉ), và mọi lệnh Git nội bộ tắt hook/signing lấy từ cấu hình repo (`core.hooksPath`, `commit.gpgSign`). `verify_changes` và `run_command` so sánh tệp với trạng thái Git trước khi chạy để ghi vào [lịch sử hoàn tác](../src/changes.rs). Đường dẫn được quy về thư mục đang mở. Tệp untracked có từ trước được bỏ qua để tránh mất dữ liệu. Với `isolation: "worktree"`, Codey dùng Git index tạm để chụp cây tệp sau khi sao chép các thay đổi hiện có và khi subagent kết thúc (bỏ qua tệp được bảo vệ và tên không biểu diễn được); hiệu giữa hai cây được lưu thành bản vá `.patch`, kể cả khi subagent đã commit. Nếu không xuất được bản vá, Codey giữ worktree và trả đường dẫn phục hồi. Xem [giới hạn worktree](WORKSPACES.md).

Quy tắc **Luôn cho phép** (`approvalRules`) chỉ áp dụng cho lệnh/tệp cục bộ. Yêu cầu thêm mạng/SDK, MCP, inject vault và ghi ứng dụng ngoài luôn cần duyệt.

Vault cục bộ nằm trong [vault.rs](../src/vault.rs) và bảng `items` kind `vault`: secret được mã hóa như khóa API (DPAPI/Keychain/`secret-tool`), không đồng bộ hay xuất backup. RPC `vault_save`/`vault_list`/`vault_delete` chỉ trả metadata, không bao giờ trả giá trị. Agent chỉ thấy tên biến (`vault_list`) và inject qua biến môi trường bằng `vault_inject` hoặc trường `vault` của `run_command`/`verify_changes`/`start_background_job`; giá trị không đi vào tham số công cụ. Lớp công cụ che mọi secret hiện có thành `[vault:NAME]` trong kết quả, approval, hook, log, artifact, citation và log job nền (kể cả dòng bị cắt giữa chừng bằng bộ che streaming).

[Điều phối tác vụ](../src/agent/tasks.rs) lọc theo dự án mà SQLite lưu cho thread. [Subagent](../src/agent/subagents.rs) nhận cùng dự án và thư mục. Agent tạo subagent theo nhu cầu trong phiên, có thể ghim tài khoản/model/effort riêng (`account`, `model`, `effort`) và gắn `task_id` để bảng việc ghi trạng thái/kết quả subagent. Agent giao việc bằng ID; `parallel_subagents` chạy tối đa 4 việc độc lập. Orchestrator dùng model đã chọn để lập kế hoạch và duyệt kết quả, tách khỏi bước thực thi; trong cả ba stage, planner và executor được gọi tối đa 4 helper subagent lá mỗi stage và helper không được gọi tiếp. [Bộ thử lại](../src/providers/retry.rs) xử lý riêng lượt HTTP đang dang dở, giữ kết quả công cụ đã chạy và gửi phần văn bản đã nhận để yêu cầu mô hình viết tiếp; HTTP 429 được thử lại có tôn trọng `Retry-After`, và `fallbackAccount`/`fallbackModel` cho phép chuyển một lần khi hết hạn mức.

[Quản lý ngữ cảnh](../src/context.rs) ước lượng token của system prompt, lược đồ công cụ và lịch sử theo cửa sổ ngữ cảnh của model hoặc `settings.contextWindow`. Khi vượt ngưỡng (mặc định 80%, đổi được bằng `contextCompactPercent`), các lượt cũ được thay bằng bản tóm tắt có cấu trúc, giữ mục tiêu đầu và các lượt gần nhất nguyên cặp lệnh/kết quả công cụ. Lịch sử bị bỏ được lưu thành artifact JSON và sự kiện `context_compacted` phát token trước/sau. Các công cụ chỉ đọc cục bộ trong cùng một phản hồi của model chạy song song khi chính sách duyệt không hỏi (Auto Review/Turbo); công cụ ghi, mạng, trình duyệt, Graphify và hook vẫn chạy tuần tự. [Skill](../src/skills.rs) của dự án được nạp từ `.codey/skills/<id>/SKILL.md` và `.agents/skills`, không ghi đè skill tích hợp và không cấp quyền mới. Với Anthropic, system prompt và công cụ cuối dùng `cache_control` để tái sử dụng prompt cache giữa các lượt. `verify_changes` chạy tối đa 180 giây mặc định (`verifyTimeoutSecs`).

[Quy tắc theo thư mục](../src/memory.rs) nạp thêm `AGENTS.md`, `CODEY.md` và `.codey/rules.md` ở các thư mục con (tối đa 3 cấp, 12 tệp, 14 KB, bỏ qua thư mục sinh và liên kết); `read_rules` nhận `path` để chỉ lấy quy tắc của các thư mục cha. `search_files`/`list_files` đọc `.gitignore` gốc và lồng nhau (negation, mẫu thư mục, neo gốc), có `include_ignored` để bỏ qua. [apply_patch](../src/changes.rs) áp dụng nhiều tệp Add/Update/Delete sau khi kiểm tra toàn bộ snapshot, ghi lịch sử hoàn tác cho cả tệp mới và tệp bị xóa, và khôi phục tệp trước nếu tệp sau lỗi. [LSP](../src/lsp.rs) tùy chọn (`lspEnabled`/`lspServers`) giữ phiên JSON-RPC stdio theo workspace, gửi `didOpen`/`didChange`, chờ `publishDiagnostics` có timeout và đính kết quả vào tool result sau khi sửa tệp.

[MCP](../src/mcp.rs) dùng `server/discover` cho [MCP 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning) và `initialize` cho các phiên bản 2025-11-25, 2025-06-18, 2025-03-26 và 2024-11-05. Codey hỗ trợ stdio và [Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) qua HTTPS hoặc HTTP loopback, nhận JSON hoặc SSE. Phiên bản 2024 cần stdio vì Codey chưa hỗ trợ giao thức HTTP+SSE cũ. `connect` chạy `tools/list`, thêm `resources/list`/`prompts/list` khi server công bố capability; RPC `refresh_app` làm mới tools/resources/prompts cho kết nối đã lưu. Mỗi `tools/call` mở phiên mới, giới hạn 90 giây và 4 MiB dữ liệu nhận; `resources/read`, `resource_read` và `prompts/get` được mở thành công cụ `m_*` có nonce và citation. Multi Round-Trip Requests (`resultType: "input_required"`, `inputRequests`, `requestState`) được xử lý tối đa 4 vòng: Codey phát sự kiện `input_request` để người dùng trả lời elicitation rồi gửi lại `inputResponses`. Khi tổng catalog MCP vượt `mcpToolLimit` (hoặc `mcpDeferredTools` bật), công cụ được ẩn sau `mcp_search_*`/`mcp_call_*`; `mcpDeferredTools` nhận `auto`/`always`/`never`. Với HTTP, OAuth 2.1 PKCE tự khám phá metadata bảo vệ/tài nguyên, đăng ký client động khi có `registration_endpoint` (hoặc dùng `oauthClientId`/`oauthClientSecret`), mở trình duyệt qua loopback và làm mới token hết hạn; token lưu trong khóa DPAPI (Windows) hoặc OS keychain (macOS/Linux) của apps và cập nhật không đổi `updated` của kết nối. Sampling/roots/logging theo 2026-07-28 đã bị đánh dấu deprecated và Codey không bật các capability đó.

Giao diện **Cài đặt** gom các trang Mô hình, Kết nối, Công cụ & Code Mode và Giám sát vào các mục có thanh điều hướng sticky, giữ các thao tác hằng ngày trên thanh bên chính (Chat mới, Tìm kiếm, Việc cần làm). Các nút ít dùng như bảng phím tắt, trình duyệt và giám sát được đưa vào Cài đặt; trang nhúng dùng chung trạng thái job/duyệt với chế độ Code Mode. Trang Kết nối có nút làm mới công cụ và hiển thị resources/prompts. Trang Agent cấu hình ngưỡng tự nén, timeout/số lần tự sửa verify, ngân sách cộng dồn theo chat/dự án, fallback account/model, mức giới hạn MCP và danh sách quy tắc Luôn cho phép. Bảng Giám sát hiển thị thêm mức sử dụng theo ngày/theo chat và số lượt ước tính.

[Lịch sử tệp](../src/changes.rs) nằm trong `changes.sqlite` và được lọc theo đường dẫn thư mục. Trước khi duyệt, Codey đọc nội dung hiện có và tạo bản so sánh. Sau khi duyệt, Codey kiểm tra lại trước khi ghi. Lệnh hoàn tác so sánh nội dung trên đĩa với bản sau khi ghi. Các bản chụp là văn bản chưa mã hóa, tồn tại độc lập với lịch sử chat. Thay đổi tệp tracked (sửa/xóa) và tệp mới tạo bởi `run_command`/`verify_changes` trong repo Git cũng được ghi vào nhật ký này; tệp untracked đã tồn tại trước lệnh không bị đụng tới. Công cụ bên ngoài chạy ngoài Codey vẫn không tạo bản chụp.

## Code Mode

Codey áp dụng [mô hình Code Mode của Cloudflare](https://blog.cloudflare.com/code-mode/) bằng [QuickJS cục bộ](../src/code_mode.rs). Trong chế độ `code`, mô hình chỉ nhận công cụ `code_mode`. Mỗi lần chạy tạo một runtime mới trong tiến trình Rust, không cung cấp trực tiếp mạng, tệp, biến môi trường hay trình nạp mô-đun.

Script là thân hàm JavaScript bất đồng bộ hoặc hàm `async (codemode) => { … }`. Dùng `codemode.search(query)` để tìm tối đa 32 công cụ, `codemode.describe(name)` để đọc lược đồ và `await codemode.call(name, args)` hoặc `await codemode.list_tasks({})` để gọi. Chỉ giá trị JSON trả về cuối cùng đi vào lịch sử công cụ của mô hình.

```js
const tasks = await codemode.call("list_tasks", {})
return tasks.filter(t => !t.done && t.priority === 2).map(t => t.title)
```

Mỗi script có 32 MiB bộ nhớ, 256 KiB ngăn xếp, tối đa 16 lần gọi tuần tự và 2 giây chạy JavaScript, trừ thời gian chờ Rust. Mã nguồn, tham số mỗi lần gọi và kết quả cuối có giới hạn riêng 64 KiB. Mỗi phản hồi công cụ qua cầu nối tối đa 1 MiB.

## Dữ liệu và kết nối

[Hồ sơ Supabase](SYNC.md) phân vùng việc, dấu xóa và tùy chọn theo dự án và tài khoản. Các lệnh ghi việc và cài đặt gửi `scope`, riêng đồng bộ gửi thêm `revision`. Khi đăng xuất hoặc đổi quyền, phản hồi cũ bị loại bỏ. Chat, nháp, quyền duyệt và thông tin kết nối vẫn gắn với thư mục dữ liệu cục bộ.

[Store](../src/db.rs) lưu SQLite ở `CODEY_HOME/codey.sqlite`, mặc định trên Windows là `%LOCALAPPDATA%\Codey\codey.sqlite`. Khóa chính là `(kind, id)`. Mỗi tài khoản có UUID riêng. Trường `key` được tách khỏi JSON và bảo vệ bằng DPAPI trên Windows, macOS Keychain (`security`) hoặc Linux libsecret (`secret-tool`) trên các nền tảng khác; nền tảng không có keychain từ chối lưu khóa. Nội dung hội thoại, Todo, nhật ký và đối số stdio vẫn là dữ liệu đọc được. Không đặt bí mật trong các trường này.

Đăng nhập ChatGPT đi qua Codex CLI với `CODEX_HOME` riêng theo UUID và kho đăng nhập hệ điều hành. Khi chọn mô hình từ xa, Codey gửi lịch sử hội thoại, mô tả công cụ và kết quả liên quan đến nhà cung cấp. Ảnh được truyền theo định dạng của từng API. Codex CLI nhận ảnh qua tệp tạm trong thư mục phiên. Codey dọn các tệp này khi kết thúc lượt bình thường. Hai kết nối [GitHub và Linear](../src/apps.rs) đọc issue và hỗ trợ tạo pull request/comment/cập nhật issue; mọi hành động ghi ứng dụng ngoài luôn phải duyệt. Token ước tính dùng bộ đếm Unicode-aware dùng chung giữa context compaction và usage fallback, tính cả ảnh và tool schema.

## Rattle và Blood

* [Rattle](../rattle/src/lib.rt) định nghĩa `gate`, `gate_policy`, `allow_step`, `allow_budget` và `allow_subagent`, đặt trần 200 vòng và 1.000 lần gọi công cụ, với ngân sách thực tế tùy cấu hình. Mỗi lượt cho phép tối đa 24 lần khởi chạy subagent, không đệ quy. `ask` yêu cầu duyệt các mức rủi ro 1–6. `auto_review` tự duyệt thao tác thường, kể cả thêm và sửa Todo, và hỏi với thao tác nhạy cảm theo `harness::sensitive_reason`. `turbo` bỏ bước duyệt cho mọi công cụ hợp lệ, kể cả shell và MCP. Riêng lệnh xin Internet hoặc SDK ngoài workspace luôn cần duyệt một lần. Plan vẫn chặn ghi. Cargo loại bỏ các dòng `#[total]` và `ensures`, rồi dùng rustc biên dịch phần thân tương thích Rust. Trên Linux x86-64, chạy [scripts/verify-linux.sh](../scripts/verify-linux.sh) để kiểm chứng qua Bazel/Rattle khi có sẵn.
* [Blood](../blood/lib.blood) cung cấp 3 hàm thuần trong [priority.wasm](../public/priority.wasm): `rank_task`, `score_match` và `context_health`. [Bộ nạp](../public/priority.js) dùng JavaScript dự phòng khi WebAssembly không khả dụng. [Tài liệu Blood](../blood/README.md) mô tả kiểm thử đối chiếu hai cách tính.
