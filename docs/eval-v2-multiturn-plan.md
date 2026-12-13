# Plan: Đánh giá Multi-turn Agentic `engram` trên Kaggle Benchmarks (`engram-eval-v2`)

- **Workspace:** `$KAGGLE_BENCH_DIR`
- **Mục tiêu:** Đo hiệu quả thực chứng của `engram` (`eg`) trong chế độ **đa lượt (multi-turn tool-use)** — nơi agent tự chọn công cụ, đọc mã nguồn và truy vết nhiều chặng — đối đầu trực tiếp với coding agent dùng tìm kiếm/đọc file chuẩn (`baseline-fs`).
- **Chiến lược 2 bước:**
  1. Chốt bộ số v2 công bố được trên `cattrs` (40 mẫu đối chiếu 1-1 với v1.1 single-turn).
  2. Mở rộng sang repo Python cỡ trung–lớn thứ 2 nếu cần kiểm chứng thêm độ phủ đồ thị.
- **Phạm vi tuân thủ & Cách ly:** Chạy 100% qua `kaggle b` + `kaggle_benchmarks` (cá nhân, phi thương mại, chỉ dùng mã nguồn MIT công khai). Mọi lệnh `eg` truyền `--no-journal` và cô lập `ENGRAM_GLOBAL_DIR` tới thư mục rỗng tạm.

---

## 1. Thiết kế thực nghiệm v2

### Các nhánh so sánh (Arms)
Giữ giống hệt model, `reasoning="low"`, `temperature=0`, `max_tokens=2048`/lượt, `MAX_TURNS=10` (+ 1 lượt chốt JSON nếu chạm trần), `MAX_TOOL_OUTPUT_CHARS=6000` và output schema cuối:

| Nhánh | Công cụ được cấp | Vai trò |
| --- | --- | --- |
| **`baseline-fs`** | `grep_search`, `find_files`, `read_file` (tối đa `150` dòng/lần đọc) | Baseline coding agent chuẩn, không có `eg`. |
| **`engram-routed`** | Toàn bộ `baseline-fs` + 10 tool `eg_*` read-only (`eg_search`, `eg_context`, `eg_callers`, `eg_callees`, `eg_impact`, `eg_imports`, `eg_symbols`, `eg_reuse`, `eg_mem_query`, `eg_mem_get`) + system prompt 3-trụ cột `engram-first` | Treatment chính: đo giá trị thực khi agent có `eg` và biết routing dùng `eg` trước. |
| **`engram-unrouted`** *(ablation trên 1–2 model rẻ)* | Giống hệt `engram-routed` nhưng **không** có hướng dẫn `engram-first` | Tách đóng góp của công cụ `eg` khỏi prompt routing. |

### Thực thi `eg` & Giao thức gọi tool trên Kaggle
- **Binary `eg` tĩnh trên Linux Kaggle:** Build `target x86_64-unknown-linux-musl` bằng Docker (`rust:1-alpine`), đóng gói vào private Kaggle Dataset `<kaggle-user>/engram-eval-v2-bundle`, copy sang `/tmp/eg && chmod 0755` lúc chạy trên Kaggle (100% parity với sản phẩm thật).
- **Giao thức tool-use (Phase 0 spike quyết định):** Thử nghiệm **Native Function Calling** (`llm.respond(tools=[...])`) trên cả 5 model qua proxy; nếu 5/5 model pass `0%` lỗi proxy thì dùng Native, ngược lại chuyển đồng loạt sang **Structured JSON ReAct** (`user`/`assistant` thuần) cho toàn bộ 5 model để đảm bảo công bằng.
- **Sandbox:** Chặn `..`, đường dẫn tuyệt đối và truy cập trực tiếp `.engram/*` ở `read_file`/`grep_search`/`find_files` (chỉ đọc memory qua `eg_mem_*`; `baseline-fs` đọc `docs/DECISIONS.md`).

---

## 2. Bộ 40 bài test v2 & Nâng cấp công bằng

Giữ 40 mẫu đối xứng với v1.1 để so sánh trực tiếp **Single-turn (v1.1)** vs **Multi-turn (v2)**:
1. **Impact & Blast Radius (10 mẫu, gồm 2 leaf):** Agent tự kết hợp `eg_callers`/`eg_impact` và `read_file` để kiểm chứng phụ thuộc thực tế; chấm Macro F1 (`affected_files` + `affected_tests`).
2. **Cross-file Root Cause (10 mẫu):** Cấp pytest failure/traceback thực (lọc bỏ đường dẫn tuyệt đối và dòng bị mutate). Agent tự lần từ test → production file qua nhiều lượt; chấm Exact Match `(root_file, root_symbol, cause_code)` (bỏ tiền tố `src.`).
3. **Anti-reinvention / Reuse (10 mẫu: 8 positive + 2 negative):** Tuyệt đối không rò rỉ tên hàm thật trong đề; chấm `ast.parse` + AST call-site + `declared_ok`.
4. **Persistent Memory (10 mẫu: 5 true / 5 false):** Mở rộng `v2_memory_notes.json` & `V2_DECISIONS.md` lên **45–60 ghi chú** (thêm nhiều distractor, cặp `--supersedes` và `[stale-ref]`) để thử thách khả năng xếp hạng/lọc của `eg_mem_query` vs `grep_search`; chấm Exact Match `(rule_key, violates_rule)` (chuẩn hóa bỏ hậu tố `-rN`).

---

## 3. Telemetry đa lượt & Tiêu chí hoàn thành (DoD v2)

Mỗi file `*.run.json` cộng dồn metrics qua **tất cả các request trong episode**:
- **Accuracy / F1 & Paired Delta (`pp`)** + `W/T/L` + **95% pooled paired bootstrap CI**.
- **Total Input Tokens tích lũy** + **Input Token Savings (%)** + **$/pass**.
- **Hiệu quả quỹ đạo:** `Median Turns`, `Mean Tool Calls`, `eg_call_share`, `Max-Turn %`.
- **Failure Taxonomy:** `max_turns_exhausted`, `ignored_eg_tools`, `eg_retrieval_gap`, `reasoning_error`, `parse_or_tool_error`.

### DoD v2
- `0%` lỗi hệ thống/sandbox; `< 2%` parse error đầu ra cuối.
- `engram-routed` có `eg_call_share >= 30%`.
- `engram-routed` đạt **độ chính xác bằng hoặc cao hơn `baseline-fs`** ở nhóm lõi (`impact + rootcause`), đồng thời giảm **>= 30% tổng input tokens tích lũy** và giảm `$/pass` trên 5 model (`gemini-3.8-flash`, `gemini-3.1-flash-lite-preview`, `gpt-5.4-nano-2026-03-17`, `gpt-oss-120b`, `claude-sonnet-5-default`).

---

## 4. Lộ trình triển khai

- **Phase 0:** Build binary `eg-linux-x86_64` tĩnh qua Docker + chạy spike giao thức tool trên 5 model.
- **Phase 1:** Tạo `v2_memory_notes.json`, `V2_DECISIONS.md`, `scripts/build_v2_bundle.py` (kèm pytest traceback thực) và test unit sandbox (`scripts/test_v2_sandbox.py`).
- **Phase 2:** Cài đặt `tasks/engram_eval_v2.py`, `scripts/summarize_runs_v2.py` và chạy smoke test cục bộ (`8` mẫu × `2` arms).
- **Phase 3:** Upload `engram-eval-v2-bundle`, push `engram-eval-v2` (validation trên `gemini-3.8-flash`), chạy 3 model rẻ trong quota ngày 1 (`$5.22`), chạy ablation `engram-unrouted`, và chạy `claude-sonnet-5-default` (ngày 1 nếu đủ quota hoặc ngày 2).
- **Phase 4:** Tổng hợp `REPORT_V2.md`, đối chiếu v1.1 vs v2, chạy `hygiene_check.sh`.
