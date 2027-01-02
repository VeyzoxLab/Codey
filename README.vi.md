# Codey 0.4.2.1

[Code signing policy](docs/CODE_SIGNING.md) · [Quyền riêng tư và gỡ ứng dụng](docs/PRIVACY.md)

Codey dùng **MSIX** cho bộ cài Windows x64. Bản Official dành cho Microsoft Store. Gói tạo trên máy chưa ký số. Để chạy thử trực tiếp, giải nén bản ZIP và mở **Codey.exe**. Sao lưu hồ sơ trước khi chuyển từ MSI sang MSIX.

Dùng `npm run installer` cho Community và `npm run installer:official` cho Official. Cần Windows PowerShell và MakeAppx của Windows SDK. Xem [cấu hình Partner Center và kiểm thử MSIX](docs/MSIX.md).

Không gian làm việc tiếng Việt trên Windows x64, kết hợp chat AI, danh sách việc và công cụ lập trình. Nếu đã tải bản Windows, giải nén rồi mở **Codey.exe**. Nếu dùng mã nguồn, xem mục Phát triển. Chạy bản đã biên dịch chỉ cần WebView2 Runtime, không cần cài Node, Rust hoặc Blood.

![Màn hình chính Codey](docs/home.png)

## Dùng ngay

1. Nhập `/todo Chuẩn bị bản demo ngày mai` trong khung chat. Gõ `/today` để xem việc đến hạn và quá hạn. Hai lệnh chạy tại máy khi bật các công cụ Todo trong chế độ Agent.
2. Mở **Việc cần làm** để sửa ghi chú, hạn, ưu tiên, việc con hoặc dự án. Chọn **Bảng** để kéo thẻ giữa **Cần làm**, **Đang làm** và **Đã xong**. Bạn cũng có thể đổi trạng thái bằng menu trên thẻ. Nhập tên dự án mới trong một công việc để tạo nhóm. Hoặc nhập việc trực tiếp dưới **Việc hôm nay** rồi nhấn Enter.
3. Chọn **Mô hình → Thêm tài khoản**. Đặt tên riêng cho từng tài khoản. Chọn **Lệnh cục bộ** trong khung chat để trở về chế độ lệnh. Chế độ này không có LLM đi kèm.
4. Chọn **Thư mục** ở góc trên phải nếu muốn agent đọc mã, đề xuất ghi tệp hay chạy lệnh. Có thể tắt từng công cụ ở **Công cụ**.
5. Chọn **Lập kế hoạch** và yêu cầu một checklist. Nút **Thêm checklist** chuyển các dòng `- [ ]` thành Todo. Mở từng việc và chọn **Giao cho Agent** để xem, chỉnh rồi gửi nội dung.

## Phiên làm việc

- Chọn **Tạo dự án**, đặt tên và chọn thư mục nếu cần. Các chat trong dự án dùng chung một danh sách việc cục bộ. Danh sách này tách khỏi bảng việc cá nhân và đồng bộ Supabase.
- **Chat mới** ngoài dự án bắt đầu không có thư mục. Bạn có thể gắn thư mục thủ công hoặc chuyển chat vào dự án trong tùy chọn cuộc trò chuyện. Khi xóa dự án, Codey giữ các chat và tệp trên đĩa, gỡ liên kết thư mục và xóa danh sách việc, bản nháp ở trang dự án cùng lịch của dự án.

- Chat mới và từng hội thoại lưu bản nháp riêng. Bạn có thể mở nhiều chat đồng thời, xem phiên đang chạy phía trên và quay lại bằng một lần bấm. Khi AI đang trả lời, nhấn Enter để xếp tin tiếp theo vào hàng đợi của chat đó.
- Khi một lượt bị dừng, bị lỗi hoặc ứng dụng đóng, chọn **Tiếp tục hàng đợi** để chạy lại các tin đang chờ. Hàng đợi giữ tài khoản, model, chế độ và thư mục lúc xếp tin. Các tác vụ chỉ chạy trong lúc Codey đang mở.
- Dùng **…** cạnh tên cuộc trò chuyện để ghim, đổi tên, tạo nhánh, lưu trữ hoặc xuất văn bản Markdown. Nút sửa tin và thử lại tạo nhánh riêng, giữ nguyên cuộc trò chuyện gốc.
- Gõ `/` để chọn nhanh lệnh hoặc chế độ. Gõ `@` để tìm trong thư mục đã chọn. Trong bảng bên phải, bạn có thể đọc tệp, đính kèm một đoạn và xem danh sách việc mà không rời chat.
- Kéo thả tệp vào khung soạn, bấm **+** hoặc dán ảnh. Mỗi lượt hỗ trợ 6 tệp, văn bản UTF-8 tối đa 150 KB mỗi tệp, ảnh PNG, JPEG hoặc WebP tối đa 3 MiB mỗi ảnh và tổng ảnh khoảng 9 MB. Chọn mô hình có hỗ trợ hình ảnh.
- Khi Agent gọi `write_file`, xem các dòng thêm và xóa trước khi duyệt. Chọn **Để sau** nếu muốn chuyển sang chat khác. Sau khi ghi, mở **Thay đổi** để xem lại và hoàn tác. Codey từ chối ghi hoặc hoàn tác nếu nội dung trên đĩa đã thay đổi so với bản đã duyệt. Hoàn tác tệp mới sẽ gỡ tệp đó. Trong repo Git, thay đổi của tệp tracked do lệnh shell tạo ra cũng được ghi vào lịch sử hoàn tác; thao tác từ MCP và ứng dụng bên ngoài vẫn không có trong lịch sử này.

![Bảng việc](docs/board.png)

![Kiểm tra thay đổi và hoàn tác](docs/changes-panel.png)

## Hiệu ứng Thinking

Mở **Cài đặt → Cá nhân hóa → Hiệu ứng Thinking** để xem hai chuyển động màu tím dựa trên [mẫu Thinking](https://www.pinterest.com/pin/1105563408566442204/). Chế độ **Tự động** dùng **Lan tỏa** khi chờ mô hình và **Xoay** khi chạy công cụ hoặc xử lý kết quả. Bấm một mẫu để dùng cố định. Nếu Windows tắt hiệu ứng động, Codey hiển thị lưới đèn tĩnh. Đây là chỉ báo hoạt động của phiên.

![Hai hiệu ứng Thinking của Codey](docs/thinking.gif)

## Mô hình và tài khoản

Nhấn **Chọn model** cạnh nút chế độ hoặc gõ `/models`. Chọn tài khoản, sau đó mở danh sách model bằng cách nhấn tên model hoặc biểu tượng bộ xử lý bên cạnh tài khoản. Gõ để lọc, dùng ↑ ↓ và Enter hoặc chọn **Dùng** để nhập ID riêng. Với ChatGPT, **Tự động** để Codex CLI chọn model. Nếu phiên bản CLI chưa hỗ trợ liệt kê, vẫn có thể nhập ID.

Lựa chọn ở chat mới dùng làm mặc định cho lần sau. Đổi model trong một cuộc trò chuyện chỉ áp dụng cho cuộc đó. Bảng Git tạo nháp review theo đúng thư mục, tài khoản và model của chat nguồn. Mỗi yêu cầu của subagent có nút duyệt riêng. Chọn **Tạo subagent** trong menu model hoặc dùng `/subagent`. Đặt tên, chọn model và quyền, sau đó gửi tin nhắn để giao việc.

Chọn **Orchestrator** hoặc `/orchestrator` để đặt model điều phối và model thực thi cho chat. Có thể chọn hai nhà cung cấp khác nhau và lưu mặc định trong Công cụ. Cả hai nhận ngữ cảnh chat cùng tệp đính kèm. Trong Orchestrator, cả planner và executor đều có thể giao tối đa 4 subagent helper mỗi stage (`create_subagent`, `invoke_subagent`, `parallel_subagents`); helper của planner chỉ đọc, helper không gọi thêm subagent, và tất cả dùng chung ngân sách cùng chính sách duyệt.

![Chọn model trong chat](docs/model-picker.png)

**Mức suy luận** được lưu riêng cho từng model của mỗi tài khoản. Mở menu model hoặc bấm **Tải lại model** để cập nhật lựa chọn. Codey đọc các mức và giá trị mặc định từ [Codex CLI](https://learn.chatgpt.com/docs/app-server#list-models-modellist), [Claude](https://platform.claude.com/docs/en/api/models/list), [OpenRouter](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens#discovering-per-model-reasoning-options) và các máy chủ tương thích có công bố danh sách. Với ChatGPT, model **Tự động** dùng thông tin của model mặc định do CLI trả về.

Chọn **Tự động** để bỏ tham số effort và dùng mặc định của model. [API liệt kê model của OpenAI](https://developers.openai.com/api/reference/resources/models/methods/list) chưa công bố các mức này. Bạn có thể nhập giá trị tùy chỉnh nếu biết model hỗ trợ. Codey chỉ đọc danh mục và không gửi tin nhắn thử để dò mức suy luận.

- **ChatGPT (Login with ChatGPT)** dùng [Codex CLI chính thức](https://developers.openai.com/codex/auth). Codey tự tìm CLI trong PATH, npm hoặc gói Microsoft Store hợp lệ. Hỗ trợ cả **trình duyệt (OAuth)** lẫn **mã thiết bị (Device Code)**, cùng nút đăng xuất và chọn mức suy luận (`effort`). Mỗi hồ sơ dùng `CODEX_HOME` riêng và kho thông tin đăng nhập của hệ điều hành.
- **OpenRouter OAuth** hỗ trợ đăng nhập qua trình duyệt bằng OAuth PKCE để tự cấp khóa API riêng (hoặc dán khóa thủ công).
- **Google Gemini OAuth** hỗ trợ đăng nhập Desktop OAuth (Client ID / Secret / Project ID).
- **Ollama, LM Studio, vLLM & Open WebUI** dùng mô hình chạy trên máy (`11434`, `1234`, `8000`, `3000`). Bấm **Tải model** để chọn model đang cài.
- Danh mục có 41 lựa chọn, gồm OpenAI, Anthropic, Gemini, DeepSeek, Command Code, các cổng mô hình và API tương thích Chat Completions. Tính khả dụng của từng model phụ thuộc tài khoản và máy chủ.
- Agent chính có thể gọi subagent riêng lẻ hoặc song song; có thể ghim tài khoản/model/effort riêng, gắn việc dự án để bàn giao hoặc chạy trong Git worktree cách ly (diff lưu thành artifact). Rattle giới hạn 24 lượt khởi chạy mỗi lần trả lời và chặn đệ quy.
- **Chat** chỉ trả lời. **Lập kế hoạch** dùng công cụ đọc. **Agent** có thể yêu cầu thay đổi. **Code Mode** cho mô hình kết hợp công cụ bằng JavaScript theo [thiết kế Cloudflare](https://developers.cloudflare.com/agents/tools/codemode/how-it-works/). Codey chạy QuickJS tại máy. Có thể chạy đoạn mã mẫu ngay trong **Công cụ**, kể cả khi chưa kết nối AI.

## Kết nối và quyền riêng tư

Trong **Kết nối**, thêm [GitHub](https://docs.github.com/en/rest/issues/issues) hoặc [Linear](https://linear.app/developers/graphql) để đọc và nhập issue thành Todo, đồng thời agent có thể tạo pull request, bình luận và cập nhật issue (luôn cần duyệt). Với MCP, chọn URL Streamable HTTP hoặc một chương trình stdio tin cậy; Codey hỗ trợ elicitation nhiều vòng, prompts, tự ẩn catalog lớn sau công cụ tìm/gọi và nút làm mới kết nối. Bấm vào kết nối đã lưu để xem công cụ, tài nguyên và prompt. Tắt công tắc để ẩn kết nối khỏi các lượt agent tiếp theo.

- Lịch sử, cài đặt và việc nằm tại `%LOCALAPPDATA%\Codey\codey.sqlite`. Có thể đặt `CODEY_HOME` trước khi mở để đổi thư mục dữ liệu. Khóa API được bảo vệ bằng [Windows DPAPI](https://learn.microsoft.com/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata); trên macOS dùng Keychain và Linux dùng libsecret (`secret-tool`). Nội dung chat, ảnh và tệp đính kèm, bản nháp, hàng đợi, ghi chú, đối số stdio và bản xuất JSON không mã hóa. Tệp `changes.sqlite` trong cùng thư mục lưu cả bản trước và sau mỗi lần ghi qua `write_file` và thay đổi tệp tracked do lệnh shell tạo ra. Xóa cuộc trò chuyện không xóa lịch sử tệp.
- **Vault cục bộ**: mở tab **Vault** ở bảng bên phải hoặc gõ `/vault` để lưu secret theo chat hoặc theo dự án. Giá trị được mã hóa cục bộ (DPAPI/Keychain/libsecret), chỉ ghi trong giao diện và không bao giờ trả cho model, log hay bản sao lưu. Agent chỉ thấy tên biến (`vault_list`) và có thể xin inject biến môi trường cho lệnh qua `vault_inject` hoặc trường `vault` của công cụ lệnh/kiểm chứng/job nền; mỗi lần inject đều cần duyệt và output được thay bằng `[vault:NAME]`.
- **Đồng bộ tùy chọn** ở **Cài đặt → Tài khoản**. Bản cộng đồng mặc định lưu dữ liệu trên máy. Để đăng nhập và đồng bộ, hãy [cấu hình Supabase](docs/SYNC.md#dự-án-supabase-riêng) rồi mở lại Codey. Bản 0.4 yêu cầu đăng nhập lại với phiên Supabase cũ. Việc và cá nhân hóa từ bản 0.3 vẫn ở vùng ngoại tuyến. Mỗi hồ sơ mới bắt đầu với đồng bộ tắt. Chỉ dùng **Sao chép từ máy** sau khi kiểm tra hồ sơ đích. Chat, nháp, hàng đợi, tài khoản AI và quyền công cụ dùng chung trên máy và không đồng bộ qua Supabase. Xem [hướng dẫn đồng bộ](docs/SYNC.md).
- Khi dùng AI, tối đa 40 tin gần nhất trong cuộc chat, ảnh và tệp văn bản đính kèm, chỉ dẫn, mô tả công cụ và kết quả được sử dụng có thể gửi tới nhà cung cấp đang chọn. Tạo chat mới nếu muốn tách ngữ cảnh giữa tài khoản. Nút mic dùng dịch vụ nhận giọng nói của trình duyệt nếu có, dịch vụ này có thể xử lý âm thanh trực tuyến. WebView không hỗ trợ thì dùng Windows + H.
- Trên Windows, PowerShell, lệnh kiểm tra, lệnh nền và MCP stdio chạy trong AppContainer mặc định ngoại tuyến. Agent có thể xin Internet chiều đi hoặc quyền đọc và chạy SDK ngoài workspace cho từng lệnh. Turbo vẫn yêu cầu duyệt quyền bổ sung; mọi thao tác ghi của GitHub/Linear và MCP cũng cần duyệt, còn quy tắc **Luôn cho phép** chỉ áp dụng cho lệnh/tệp cục bộ. Shell có thể sửa và xóa tệp trong thư mục đã chọn; trên macOS/Linux Codey dùng Seatbelt/bubblewrap khi có sẵn. MCP stdio không được cấp quyền vào dự án. Dừng một lượt không hoàn tác các thay đổi. Xem [giới hạn, hook và cách kiểm thử](docs/WORKSPACES.md).
- Code Mode giới hạn bộ nhớ và thời gian trong tiến trình. Không dùng làm môi trường cách ly cấp hệ điều hành để chạy mã không tin cậy. Mỗi cuộc chat chạy một lượt tại một thời điểm. Các cuộc chat khác có thể chạy song song, kể cả trên cùng thư mục.

## Phím tắt

| Phím | Tác vụ |
| --- | --- |
| Ctrl I | Chat mới |
| Ctrl K | Tìm việc hoặc hội thoại |
| Ctrl J | Thêm việc |
| Ctrl B | Đóng hoặc mở thanh bên |
| Ctrl P hoặc Ctrl E | Bảng tệp |
| Ctrl , | Cài đặt |
| Ctrl / | Danh sách phím tắt |
| Enter / Shift Enter | Gửi hoặc xếp hàng / xuống dòng |

## Trình duyệt và kỹ năng

Bấm biểu tượng quả địa cầu hoặc chọn `/browse`. Khi có Edge hoặc Chrome, bạn có thể nhấn, kéo, gõ và cuộn trực tiếp trên trang. Chọn **Tiếp quản** để chặn các lệnh trình duyệt tiếp theo của AI sau khi thao tác hiện tại hoàn tất. **Trả quyền** cho phép AI dùng lại công cụ. Đóng bảng vẫn giữ phiên, nút nguồn kết thúc phiên. Codey giữ tối đa bốn phiên tạm, tách theo hồ sơ và cuộc trò chuyện.

Kéo mép trái để thay đổi độ rộng bảng, nhấn đúp để đặt lại. Dùng nút phóng lớn để xem rộng hơn và Esc để quay về.

Chọn `/skills` hoặc nhập `/skill ui-review` kèm URL trong chế độ Agent. Kỹ năng là hướng dẫn thao tác cục bộ, tuân theo quyền của các công cụ đang bật.

## Phát triển

Dùng hai terminal chạy `npm run dev` (Community, 4180) và `npm run dev:official` (Official, 4181). Bản Official cần [.env.official](docs/SYNC.md). Hai bản dùng chung mã nguồn, có hồ sơ và thư mục build riêng. Xem [bảng lệnh](README.md#development).

Dùng Node.js 22.12 trở lên, Rust stable, MSVC Build Tools, Windows SDK và WebView2. Từ thư mục gốc chạy các lệnh sau trong PowerShell.

```powershell
npm.cmd ci
npm.cmd run release
.\target\release\codey.exe
```

`npm.cmd run dev` dựng giao diện rồi chạy tại `http://127.0.0.1:4180`. Sau khi sửa giao diện, dựng lại để Rust nhúng các tệp mới. `npm.cmd test` dựng bản phát hành, chạy kiểm thử Rust, Blood/WASM và kiểm thử tích hợp qua máy chủ giả lập. `npm.cmd run test:ui` chạy kiểm thử Edge ẩn. Thư mục dữ liệu thử tách khỏi hồ sơ thật. `.\target\release\codey.exe --smoke` kiểm tra cửa sổ WebView2 ẩn, mã thoát 0 khi trang chính đã hiển thị.

- **Chính sách duyệt Rattle & công cụ lập trình:** Chọn `ask` để duyệt thủ công, `auto_review` để tự duyệt thao tác thường như thêm và sửa Todo, hoặc `turbo` để cho phép cả lệnh hệ thống và MCP không cần hỏi. Xem [quy tắc](docs/ARCHITECTURE.md). Hỗ trợ sửa tệp cục bộ `edit_file` (có diff & hoàn tác), đọc quy tắc dự án `AGENTS.md` / `CODEY.md` / `.codey/rules.md`, bảng **Git** xem nhánh/diff/review bằng AI, autocomplete `@file` và đồng hồ ngữ cảnh chạy bằng **Blood WASM**.
- Xem [kiến trúc và giới hạn](docs/ARCHITECTURE.md), [quy trình biên dịch Blood](blood/README.md), [chính sách Rattle](rattle/src/lib.rt) và [script kiểm chứng Linux](scripts/verify-linux.sh). Bản Windows biên dịch phần thân chính sách bằng rustc. Bản này chưa chạy trình kiểm chứng Rattle gốc, vốn [chỉ hỗ trợ Linux x86-64](https://github.com/anthropics/rattle/blob/main/rattle/README.md).

[Logo tia chớp](ui/bolt.svg) có [bản xem chuyển động](docs/logo.html) độc lập. Bấm để phát lại. Chạy `npm.cmd run icon` để tạo lại [PNG](assets/codey-icon.png) và [ICO](assets/codey.ico) trước khi dựng. Chạy `npm run installer` cho Community hoặc `npm run installer:official` cho Official để tạo lại MSIX, EXE, hai ZIP và SHA-256.

![Logo Codey](docs/logo.gif)

[Robot pixel](ui/mascot.tsx) đổi biểu cảm theo từng cuộc chat, kể cả các phiên chạy nền. Robot nghiêng đầu khi cần bạn duyệt thao tác và nhún một lần khi hoàn tất. Khi mở lại lịch sử hoặc bật chế độ giảm chuyển động của hệ thống, bạn vẫn thấy biểu cảm tĩnh. Chạy `node tests/mascot.mjs --frames` để xuất các khung hình từ giao diện.

![12 biểu cảm của Codey](docs/mascot.gif)

Thiết kế thanh nhập lấy cảm hứng từ [Voice library của Jakub Antalík](https://www.pinterest.com/pin/1147432811357114621/). Dải chấm được vẽ bằng Canvas, không dùng ảnh mẫu trong ứng dụng.

## Lập chỉ mục mã nguồn

Nếu đã cài Graphify CLI, chạy `npm run graph` tại thư mục gốc sau khi sửa mã. Lệnh phân tích mã cục bộ, tạo `graphify-out/graph.json` và báo cáo mà không gọi mô hình AI. Thử `graphify explain persist_session` hoặc `graphify query "cloud_config"`. Git bỏ qua chỉ mục và bộ nhớ đệm. Những ngôn ngữ thiếu bộ phân tích cần được tra cứu trực tiếp trong tệp nguồn.

## Giấy phép

Mã nguồn Codey được phát hành theo [GNU General Public License phiên bản 3](LICENSE) (`GPL-3.0-only`). Các thư viện, phông chữ và biểu tượng của bên thứ ba giữ giấy phép và điều khoản sử dụng riêng. Xem [thông tin giấy phép](docs/licenses/) và [giấy phép Lobe Icons](public/logos/Lobe-Icons-LICENSE.txt).
