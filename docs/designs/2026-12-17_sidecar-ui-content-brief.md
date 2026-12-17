# Engram Sidecar (`engram-sidebar` v2) — Ý tưởng & Danh mục Dữ liệu Hiển thị

- Ngày: 2026-12-17
- Mục đích tài liệu: Chốt ý tưởng sản phẩm và toàn bộ danh mục thông tin + kiểu dữ liệu hiển thị cho `engram-sidebar` v2 để đội ngũ thiết kế chủ động quyết định palette màu, layout và typography.

---

## 1. Ý tưởng tổng quan (`engram-sidebar` v2)

- **Bối cảnh**: `engram` (đồ thị mã nguồn cục bộ + bộ nhớ dự án) và `engram-judge` (mô hình AI ngữ nghĩa kiểm tra trùng lặp code) chạy phía sau AI Coding Agent trong Antigravity.
- **Vai trò của Sidecar**: Là bảng theo dõi đặt ở khung phụ (Side Pane) ngay cạnh cửa sổ chat AI, giúp người dùng quan sát theo thời gian thực (**real-time**):
  1. **Tiến trình đang chạy**: Biết ngay khi nào Engram đang rảnh, đang phân tích đồ thị, đang nhúng vector AI (`bg_embed`), hay vừa tự động sửa index.
  2. **Mức độ tuân thủ & hoạt động**: Thấy AI có ưu tiên dùng Engram thay cho `grep`/đọc cả file không, có gộp cả các luồng subagent con trong cùng phiên chat không, và đang áp dụng những quy tắc/ghi nhớ nào.
  3. **Độ hiệu quả thực chứng**: Đo lường lượng token tiết kiệm ròng (`net_saved_tokens`), tỷ lệ nén so với file nguồn (`src_bytes`), độ trễ `p50`/`p95`, và số lượng code trùng lặp được AI Judge chặn đứng.
- **Cấu trúc thông tin**: Khung cố định ở đỉnh (**Global Chrome**) + **4 Tab** (`Overview | Evidence | Engine | Tools`) + bộ chọn **5 cửa sổ thời gian** (`session | 1h | 24h | 7d | 30d`).

---

## 2. Quy ước phân loại trong bảng

| Nhãn trạng thái | Ý nghĩa |
| :--- | :--- |
| **`Cũ`** | Thông tin đã có ở phiên bản sidecar hiện tại, giữ nguyên logic và ngữ nghĩa. |
| **`Cũ -> Nâng cấp`** | Thông tin đã có ở bản cũ nhưng được nâng cấp công thức, phạm vi đo hoặc bổ sung chi tiết mới (ghi rõ cũ vs mới). |
| **`Khôi phục`** | Dữ liệu đã được tính sẵn trong `session-view.ts` (và đã dùng ở bản Claude Code), nhưng bản Antigravity hiện tại bỏ sót chưa hiển thị. |
| **`Mới`** | Thông tin hoặc hành động hoàn toàn mới được bổ sung ở bản v2. |

---

## 3. Khung cố định (Global Chrome — Xuất hiện xuyên suốt mọi Tab)

| Thành phần / Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| `brand` (logo + wordmark) | `Cũ` | `static_asset + string` | `engram` | Biểu tượng đồ thị lục giác và tên sản phẩm. |
| `status_pill` | `Cũ -> Nâng cấp` | `object { level: enum('ok','warn','bad','idle'), label: string, pill: string, count: integer }` | `Live · OK` / `Live · Check 2` | Bản cũ chỉ báo `Live`/`Idle` + `OK`/`Check N`; bản mới phản ánh thêm trạng thái bất thường ở tab `Session` và lỗi từ `engine`. |
| `toggle_capsule` | `Cũ` | `action_trigger` | Toggle `hidden \| values \| rings` | Nút bật/tắt dải tóm tắt nhanh ở đầu trang. |
| `refresh` | `Cũ` | `action_trigger` | Force poll | Nút ép làm mới dữ liệu tức thời. |
| **Live Progress Strip** (`inflight_state`) | `Mới` | `nullable object { kind: enum('tool','build','embed'), label: string, elapsed_ms: integer, progress_done: integer?, progress_total: integer?, rate_per_sec: number?, device: string? }` | `[EMBED] rust 1,420/1,812 (78%) · metal · 145 sym/s` hoặc `[ACTIVE] reuse --deep · 3.4s` | Chỉ hiện khi có tác vụ đang chạy (`pending/`, `build.lock`, hoặc `bg_embed`); tự ẩn khi rảnh. |
| **Capsule Strip** (`capsule[]`) | `Cũ` | `array<{ label: string, value: string, level: enum('ok','warn','bad','idle') }>` | `86% \| 14.2k \| last 12s \| idx ok` | Dải tóm tắt 1 dòng (chế độ số hoặc vòng tròn ring mini); khi có lỗi hiện nút `check N`. |
| `tabs` | `Cũ -> Nâng cấp` | `array<{ id: enum('overview','evidence','engine','tools'), label: string, badge_count: integer? }>` | `Overview \| Evidence \| Engine \| Tools (7)` | Bản cũ có 3 tab (`Overview`, `Evidence`, `Tools`); bản mới thêm tab thứ 4 `Engine`. |
| `updated_age` + `total_calls` + `scope_label` | `Cũ` | `timestamp_sec + integer + enum('this chat','repo')` | `updated 2s ago · 28 calls · this chat` | Độ tươi của dữ liệu, tổng số lệnh và phạm vi đang xem. |
| **Subagent Filter Pill** (`subagentCount`) | `Mới` | `object { count: integer, mode: enum('all','parent') }` | `+2 sub` | Chỉ hiện khi phiên cha có gọi `invoke_subagent`; bấm để bật/tắt gộp dữ liệu từ subagent con. |
| `window_selector` | `Cũ -> Nâng cấp` | `enum('session','1h','24h','7d','30d')` | `session \| 1h \| 24h \| 7d \| 30d` | Bản cũ có 4 mức (`session`..`7d`); bản mới mở rộng thêm `30d` (đọc từ rollup). |
| `footer` | `Cũ` | `string` | `engram 1.5.0 · index fresh · 4,029 symbols` | Dòng trạng thái phiên bản `eg` và tóm tắt nhanh index ở chân trang. |

---

## 4. Tab 1 — `Overview`

| Khối / Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| `attention[]` (Anomalies & Diagnostics) | `Cũ -> Nâng cấp` | `array<{ level: enum('warn','bad'), signal: string, action: string, action_kind: enum('rebuild_index','copy_fix','none'), copy_payload: string? }>` | `Index stale (6 files)` + nút `Rebuild Index`; `2 broken memory refs` + nút `Copy Fix` | Bản cũ tắt hoàn toàn `anomalies` ở cửa sổ `session` và chỉ hiện chữ tĩnh; bản mới khôi phục cho `This Chat` và gắn nút hành động 1-click. |
| **Hero: `Net Saved`** (`saved`) | `Cũ -> Nâng cấp` | `object { value: integer, unit: 'tok', dollars_low: number, dollars_high: number, delta: object? { text: string, level: enum }, sparkline: number[24] }` | `18.4k tok · ~$0.05-$0.11 · +24% vs prev 24h` | Bản cũ dùng gross heuristic (`350`/`300` tok) và vẫn tính cho lệnh lặp/no-op build; bản mới dùng **Net Saved** (`gross - output_bytes/4`, gán `0` cho `dup` và `build` no-op). |
| `Adoption` | `Cũ` | `object { pct: percentage?, target_pct: 75, engram_calls: integer, discovery_calls: integer }` | `86% (18 of 21 lookups, target 75%)` | Tỷ lệ tra cứu code qua Engram so với `rg`/`grep`/`fd` do host ghi nhận. |
| `First-Try Hit` (`tiles[0]`) | `Cũ -> Nâng cấp` | `object { pct: percentage, ok_calls: integer, total_calls: integer }` | `91% (20 of 22)` | Bản cũ là `Hit rate` (`exit == 0`); bản mới tính cả việc không phải gọi `rg` kiểm tra lại trong 3 bước kế tiếp. |
| `Query p95` (`tiles[1]`) | `Cũ -> Nâng cấp` | `object { p95_ms: duration_ms?, p50_ms: duration_ms?, autobuild_count: integer, autobuild_total_ms: duration_ms }` | `14 ms (p50 4.8 ms · auto-build 1x 84 ms)` | Bản cũ gộp cả thời gian `autobuild` vào `p95` của lệnh query; bản mới tách riêng `autobuild_ms` để phản ánh tốc độ truy vấn thuần. |
| Conditional Breach Tiles (`Errors`, `Reliability`, `Stale`) | `Cũ` | `array<{ label: string, value: string, caption: string, level: enum('warn','bad','idle') }>` | `Errors: 1 (96.4% reliable)` | Chỉ xuất hiện khi `errors > 0` hoặc `reliability < 95%` hoặc `stale > 10%`. |
| `Pillars` (`Graph`, `Reuse`, `Memory`) | `Cũ -> Nâng cấp` | `array<{ key: enum('graph','reuse','memory'), calls: integer, share_pct: percentage, saved_tokens: integer }>` | `Graph 16 calls · 11.2k` | Đồng bộ công thức `net_saved_tokens` và `share_pct` nhất quán với `eg session`. |
| **Workflow Discipline Loop** (`workflow[]`, `impactStep`) | `Khôi phục` | `object { memory_first: boolean?, steps: array<{ label: string, covered: integer, total: integer, pct: percentage?, target_pct: 75, level: enum }> }` | `Memory first: yes · Search before edit: 4/4 · Impact before edit: 3/4 · Reuse after edit: 2/4` | Đã có trong `session-view.ts` nhưng bị `app.js` của Antigravity bỏ quên; khôi phục đầy đủ 4 bước quanh các đợt sửa code. |
| **Live Activity Feed** (`live.rows[]`) | `Cũ -> Nâng cấp` | `array<{ t: timestamp_sec, age: string, label: string, detail: string, level: enum, engram: boolean, is_subagent: boolean, is_dup: boolean, channel: enum('tool','mem_inject','autobuild','host') }>` | `context · 4.2 ms · 3 items · ~920 tok [sub] · 3s` | Bản cũ chỉ có lệnh `engram` và `rg`/`edit`; bản mới thêm nhãn `[sub]`, `[dup]`, sự kiện tiêm bộ nhớ (`mem_inject`) và tự sửa index (`autobuild`). |

---

## 5. Tab 2 — `Evidence`

| Khối / Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| Head-to-Head Hero Tiles (`Tokens per call`, `Latency p50`) | `Cũ` | `array[2]<{ label: string, value: number?, unit: string, baseline_caption: string }>` | `112 tok (shell search 840 tok)` · `5.1 ms (shell search 162 ms)` | Đối chứng trực tiếp kích thước câu trả lời và độ trễ trung vị do host đo. |
| `Breakdown by source` (`proof.breakdown[]`) | `Cũ` | `array<{ label: string, calls: integer, avg_tokens: integer, total_tokens: integer }>` | `engram graph (12): 128 · Grep/shell (3): 840 · Read (9): 1,620` | So sánh trung bình token/call giữa các nhóm tool Engram và công cụ đọc/tìm truyền thống. |
| `Size ratio vs shell` (`sizeRatio` / `gap`) | `Cũ` | `string` | `engram answers are 7.5x smaller than shell search` | Tỷ lệ thu gọn câu trả lời so với `rg`/shell search. |
| **Context Compression vs Source Files** (`compressionRatio`) | `Mới` | `object { ratio: number, src_bytes: integer, output_bytes: integer, avoided_tokens: integer }` | `14.2x smaller than target source files (~38.4k tok avoided)` | Đo thực tế từ tổng `files.size` trong `index.db` (`src_bytes`) chia cho kích thước trả về (`output_bytes`). |
| `Latency speedup` (`speedup`) | `Cũ` | `string` | `31x faster (5.1 ms vs 162 ms)` | Tỷ lệ tốc độ `p50` giữa Engram và `rg`/shell search. |
| `Needed a second look` | `Cũ -> Nâng cấp` | `object { pct: percentage, followed: integer, total: integer, by_tool: array<{ tool: string, pct: percentage, count: integer }> }` | `9% (2 of 22) · top: search (14%)` | Bản cũ chỉ tính tổng `%` các lệnh navigation bị `rg` theo sau; bản mới phân rã thêm `secondLookByTool`. |
| `Reminders converted` & `Lookups engram could answer` | `Cũ` | `object { converted: integer, settled: integer }` + `integer` | `Reminders used: 3 of 3` · `Missed lookups: 2` | Tỷ lệ gợi ý steering có hiệu quả và số lần host dùng `rg` thay vì Engram. |
| **Duplicate query waste** | `Mới` | `integer` | `1 repeated call on same index` | Số lần AI gọi lặp y hệt một truy vấn trên cùng snapshot `index.db`. |
| **Budget-capped answers** | `Mới` | `integer` | `2 truncated (--limit / --max-bytes)` | Số câu trả lời bị cắt trần ngân sách (nay theo dõi đầy đủ trên mọi tool, không chỉ `reuse`). |
| `Outcome Funnel` | `Cũ -> Nâng cấp` | `array<{ key: enum('ok','miss','ambiguous','blocked','error'), label: string, count: integer, pct: percentage }> + stale_count: integer` | `Hit 24 · Miss 2 · Ambiguous 1 · Blocked 1 · Error 0` | Bản cũ gộp lỗi `Security`/`Hygiene`/`Secret` vào `Ambiguous` (`exit 2`); bản mới tách rõ nhóm `Blocked`. |

---

## 6. Tab 3 — `Engine` (`Mới hoàn toàn`)

Tab mới chuyên giám sát sức khoẻ nội tại của 3 phân hệ lõi:

### 6.1. Nhóm A — `Code Graph Index`
| Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| `index.status` | `Mới` | `enum('fresh','stale','building','missing','skew')` | `[+] Fresh` / `[!] 4 stale files` | Trạng thái hiện hành của `.engram/index.db`. |
| `index.files`, `symbols`, `edges` | `Mới` | `object { files: integer, symbols: integer, edges: integer }` | `384 files · 4,029 symbols · 12,509 edges` | Quy mô đồ thị mã nguồn đã đánh chỉ mục. |
| `index.internal_resolution_pct` | `Mới` | `percentage` | `91.4%` | Tỷ lệ lời gọi nội bộ được nối cạnh thành công vs `unresolved [internal]`. |
| `index.parse_ok_pct` | `Mới` | `percentage` | `100.0% (0 parse errors)` | Tỷ lệ file được Tree-sitter phân tích không lỗi cú pháp. |
| `index.autobuild_summary` | `Mới` | `object { calls: integer, total_ms: duration_ms, last_mode: enum('noop','incremental','full')?, carried_pct: percentage? }` | `Auto-build: 1x incremental (84 ms, 98% carried)` | Lịch sử tự động cập nhật index ngầm trong cửa sổ thời gian. |
| Action `Rebuild Index` | `Mới` | `action_trigger (POST /api/build)` | Nút `Rebuild Index` | Kích hoạt `eg build` an toàn chỉ trên repo đã xác thực của phiên chat. |

### 6.2. Nhóm B — `Semantic AI Judge & Anti-Reinvention` (`engram-judge`)
| Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| `judge.available` & `device` | `Mới` | `object { available: boolean, device: enum('metal','cpu','unknown'), fallback_reason: string? }` | `[+] Metal GPU` / `[!] CPU Fallback` | Trạng thái cài đặt và phần cứng thực thi thực tế của `eg-judge`. |
| `judge.embedding_coverage_by_lang[]` | `Mới` | `array<{ lang: string, eligible: integer, active: integer, body_stale: integer, stamp_stale: integer }>` | `rust: 1,120/1,120 (100%) · ts: 282/310 (91%)` | Độ phủ vector FP16 theo từng ngôn ngữ được cài đặt checkpoint. |
| `judge.cache_hit_pct` | `Mới` | `object { pair_cache_hit_pct: percentage?, embed_cache_hit_pct: percentage? }` | `Pair Cache 88%` | Hiệu quả tái sử dụng kết quả chấm điểm từ `judge-cache.jsonl` và `EmbedCache`. |
| `judge.anti_reinvention_summary` | `Mới` | `object { duplicates_surfaced: integer, resolved: integer, preventable_loc: integer, mutants_vetoed: integer, promoted: integer, failed: integer }` | `6 duplicates · 4 resolved · 185 LOC · 3 vetoed` | Tổng hợp kết quả phát hiện trùng lặp, số cặp đã dọn, dòng code tiết kiệm và số cảnh báo sai bị `veto` chặn. |
| `judge.detectors` | `Mới` | `map<enum('D1','D2','D3','D4','D5','D_AST','YAGNI_ORPHAN','YAGNI_SINGLE_IMPL'), integer>` | `D1: 2 · D5: 3 · YAGNI: 1` | Phân bổ số phát hiện theo từng bộ dò Layer-1 và Layer-2. |

### 6.3. Nhóm C — `Project Memory & Citation-Lock`
| Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| `memory.session_surfaced[]` | `Mới` | `array<{ key: string, kind: enum('decision','gotcha','fact','procedure','directive'), channel: string, stale: boolean }>` | `[directive] original-ablations-over-forks` | Danh sách các quy tắc/ghi nhớ đang được nạp trực tiếp vào ngữ cảnh phiên chat này. |
| `memory.store_counts` & `kind_counts` | `Mới` | `object { local_notes: integer, global_notes: integer, kind_counts: map<kind, integer> }` | `14 local · 15 global (dir: 6, gotcha: 8, dec: 7, proc: 5, fact: 3)` | Tổng số note theo kho và theo 5 loại hợp lệ (sửa lỗi `convention` cũ). |
| `memory.refs_health` | `Mới` | `object { valid: integer, modified: integer, broken: integer, unverified: integer }` | `[+] 24 Valid · [!] 3 Modified · [x] 2 Broken` | Sức khoẻ liên kết Citation-Lock (`anchor_hash`) giữa ghi nhớ và mã nguồn hiện tại. |
| `memory.recall_utilization_pct` | `Mới` | `object { pct: percentage, active_notes: integer, total_notes: integer }` | `68% (19 of 28 notes active)` | Tỷ lệ note thực sự được dùng qua tất cả các kênh (`mem_query`, `mem_get`, `hook`, `mcp_init`, `graph_anchor`). |
| Action `Copy Fix` | `Mới` | `action_trigger (clipboard)` | Nút `Copy Fix` (khi `modified + broken > 0`) | Copy lệnh/prompt gợi ý để AI kiểm chứng và chạy `eg mem touch` hoặc `eg mem write`. |

---

## 7. Tab 4 — `Tools`

| Khối / Trường | Trạng thái | Kiểu dữ liệu (Data Type) | Ví dụ thực tế | Mô tả ngắn |
| :--- | :--- | :--- | :--- | :--- |
| `activity.histogram` (24 buckets) | `Cũ -> Nâng cấp` | `object { metric_mode: enum('calls','saved_tokens'), rate: string, peak: integer, peak_at: string, from: string, to: string, bars: array[24]<{ t: timestamp_sec, calls: integer, errors: integer, saved_tokens: integer, incomplete: boolean }> }` | `2.4 calls/min · 28 calls · peak 8 at 08:14` | Bản cũ chỉ vẽ theo `calls`; bản mới thêm chuyển đổi `Calls \| Saved` và cờ `incomplete: true` cho cột cuối chưa khép chu kỳ. |
| `tools[]` (Ranked Tool List) | `Cũ -> Nâng cấp` | `array<{ name: string, calls: integer, net_saved_tokens: integer, share_pct: percentage, level: enum, chips: array<{ label: string, value: integer, level: enum }> }>` | `1. context · 6.8k (37%) · calls 9 · miss 1 · dup 0 · trunc 1` | Xếp hạng theo `net_saved_tokens`; bổ sung chip `dup` (gọi lặp) và `trunc` (bị cắt ngân sách). |
| `tool_detail` (Selected Inspector) | `Cũ -> Nâng cấp` | `object { p50_ms: duration_ms?, p95_ms: duration_ms?, avg_output_tokens: integer?, miss_count: integer, miss_rate_pct: percentage, second_look_pct: percentage?, truncated_count: integer, dup_count: integer, stale_count: integer, errors: integer }` | `p50/p95: 4.1/11.2 ms · Avg Out: 145 tok · 2nd-look: 0%` | Bản cũ chỉ có `p50/p95`, `Miss`, `Errors`, `Stale`; bản mới thêm `Avg Output`, `Second-look %`, `Truncated`, và `Duplicates`. |

---

## 8. Các trạng thái hệ thống (System States)

| Trạng thái | Trạng thái định nghĩa | Điều kiện kích hoạt & Dữ liệu kèm theo |
| :--- | :--- | :--- |
| **`waiting`** | `Cũ` | `calls == 0` và chưa có hoạt động Engram ở repo khác (`elsewhere.calls == 0`). |
| **`inflight_active`** | `Mới` | `inflight_state != null` (kể cả khi `calls == 0` ở đầu phiên — hiện `Live Progress Strip`). |
| **`ready` (Healthy)** | `Cũ` | `calls > 0` và không có mục nào trong `attention[]`. |
| **`ready` (Warning / Attention)** | `Cũ -> Nâng cấp` | `attention.length > 0` (stale index, broken memory refs, CPU fallback, high miss/p95) — hoạt động ở cả `Session` lẫn các cửa sổ khác. |
| **`elsewhere`** | `Cũ` | `calls == 0` tại repo hiện tại nhưng `elsewhere.calls > 0` (hiển thị danh sách `elsewhere.repos[]` `{name, calls}`). |
| **`judge_not_installed`** | `Mới` | `index.db` tồn tại nhưng `engine.judge.available == false` (hiển thị trạng thái trung tính ở thẻ Judge trong tab `Engine`, không báo lỗi hệ thống). |
| **`error`** | `Cũ` | Không tìm thấy `eg`, `eg` quá cũ, hoặc lỗi đọc sidecar (`error: string` + nút `Retry`). |
