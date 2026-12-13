# Plan: Đánh giá hiệu quả `engram` trên Kaggle Benchmarks (`engram-eval-bench`)

- **Workspace:** `$KAGGLE_BENCH_DIR`
- **Mục tiêu:** Đo định lượng mức tăng độ chính xác (F1 / Accuracy theo điểm phần trăm `pp`) và mức tiết kiệm token / chi phí (`$/pass`) khi dùng `engram` (`eg`) so với tìm kiếm truyền thống (`naive-grep`).
- **Phạm vi tuân thủ:** Chạy 100% qua `kaggle b` + `kaggle_benchmarks` cho mục đích đánh giá ML/AI (cá nhân, phi thương mại). Chỉ dùng mã nguồn công khai/tổng hợp (giấy phép MIT/BSD/Apache), không đưa dữ liệu cuộc thi hay mã nguồn nội bộ lên Kaggle.
- **Định danh tái lập (Reproducibility Pinning):** Ghi cố định URL + commit SHA của repo mục tiêu, `eg --version`, và SHA-256 của file snapshot trong báo cáo kết quả.
- **Cách ly bộ nhớ & telemetry:** Mọi lệnh `eg` khi tạo snapshot bắt buộc truyền `--no-journal`, đồng thời đặt `ENGRAM_GLOBAL_DIR` trỏ tới thư mục rỗng tạm và dùng `eg mem query --local` để không rò rỉ ghi chú cá nhân hoặc làm nhiễu `usage.log`.

---

## 1. Thiết kế thực nghiệm & Kiểm soát biến gây nhiễu

### Phạm vi v1 vs v2
- **v1 — Single-turn Context Pack (triển khai trước):** Đo **Context Quality & Signal-to-Noise Efficiency** khi cung cấp gói ngữ cảnh dựng sẵn cho LLM. v1 không đo khả năng tự chọn công cụ (autonomous tool-routing) của agent; phần đó thuộc phạm vi **v2**.
- **v2 — Multi-turn Tool-use (tùy chọn, làm sau v1):** Cho LLM tự gọi mock tools (`grep_search + read_file` vs `eg_search + eg_context + eg_impact + eg_reuse + eg_mem_query`) trên 15–20 mẫu khó nhất theo cặp từ v1.

### Nguyên tắc Snapshot & Đóng gói dữ liệu
- **Ngôn ngữ mục tiêu v1:** Khóa v1 ở **Python** (1–2 repo Python công khai giấy phép MIT, 50–150 file `.py`, có chuỗi gọi hàm nhiều tầng, tránh các repo quá phổ biến dễ bị LLM thuộc lòng như `requests` hay `flask`). Việc khóa Python bảo đảm `ast.parse` chạy trực tiếp trong notebook Kaggle để chấm code đầu ra.
- **Đóng gói không phụ thuộc `__file__`:** File đẩy lên Kaggle chạy như notebook nên không đọc được file anh em. Nếu snapshot nén (`zlib` + `base64`) có kích thước `<= 200 KB`, nhúng **inline** trong `tasks/engram_eval_bench.py`; nếu `> 200 KB`, đóng gói thành Kaggle Dataset private và đính kèm qua `kaggle b t push -d <owner>/engram-eval-snapshot`.

### Các nhánh so sánh (Arms) & Kiểm soát biến gây nhiễu
Giữ **giống hệt** prompt template, JSON schema đầu ra và trần `max_tokens` giữa các nhánh; chỉ thay đổi khối ngữ cảnh (`context`):
- `naive-grep` (baseline mạnh, không tạo đối thủ yếu giả tạo): Dùng `rg` xếp hạng theo độ đặc hiệu của định danh, lấy cửa sổ ±15 dòng quanh vị trí khớp và cắt gọn theo ranh giới dòng ở trần `4.000` input token. Riêng nhóm 4 (*Persistent Memory*), `naive-grep` tìm trên file Markdown phẳng `docs/DECISIONS.md` chứa cùng tập quy tắc (kèm nhiễu và các mục cũ đã thay thế) để kiểm chứng khả năng truy hồi/xếp hạng/cập nhật thay thế, thay vì so "có ghi chú" với "không có ghi chú".
- `engram-pack`: Sinh tự động bằng một mẫu lệnh `eg` cố định theo từng nhóm (không chọn tay theo từng mẫu), dùng đúng cờ giới hạn production (`--max-bytes`, `--limit`).
- **Kiểm tra thuộc lòng (Anti-memorization check):** Chạy thêm nhánh `blind` (không cấp context) trên 8 mẫu smoke test cục bộ (~`$0.02 – $0.05`) để xác nhận model không giải được bài chỉ nhờ trí nhớ pretraining.

---

## 2. Bộ 40 bài test, Ground Truth độc lập & Chấm Deterministic

### Nguyên tắc chống thiên lệch vòng tròn (No Circular Ground Truth)
Cấm lấy kết quả của `eg` làm ground truth. Mọi đáp án chuẩn được dựng và kiểm chứng độc lập theo từng nhóm:
1. **Nhóm 1 (Impact & Blast Radius, 10 mẫu, gồm 1–2 mẫu leaf/0-impact):** Kiểm chứng bằng rà soát mã nguồn thủ công + kiểm tra gãy chữ ký (`pytest` / static typecheck / `rg` toàn repo).
2. **Nhóm 2 (Cross-file Root Cause, 10 mẫu):** Lỗi nhiều chặng có thật hoặc cấy chủ đích, xác nhận bằng unit test thất bại trước khi sửa.
3. **Nhóm 3 (Anti-reinvention / Reuse, 10 mẫu: 8 positive + 2 negative control):** 8 mẫu yêu cầu tái sử dụng canonical helper đã rà soát thủ công; 2 mẫu negative control không có helper phù hợp (kỳ vọng `reused_symbol` là `null`).
4. **Nhóm 4 (Persistent Memory, 10 mẫu: 5 `violates_rule=true` / 5 `violates_rule=false`):** Tự biên soạn 10 quy tắc/gotcha kiến trúc (gồm 2 ca `--supersedes` và 1 ca `[stale-ref]`), nạp vào `.engram/memory.db` cho `engram-pack` và phản chiếu sang `docs/DECISIONS.md` cho `naive-grep`.

**Cổng Retrieval Ceiling ($0 quota):** Trước khi chạy LLM, đo recall/precision của `eg` trên tập ground truth độc lập để tách rạch ròi lỗi truy hồi của `eg` với lỗi suy luận của LLM ở Giai đoạn 4.

### Bảng 40 bài test & Schema chấm tự động (không dùng LLM-as-a-Judge)

| Nhóm kịch bản | Số mẫu | Lệnh `eg` chuẩn bị ngữ cảnh | Schema JSON đầu ra kỳ vọng | Chỉ số chấm deterministic |
| --- | --- | --- | --- | --- |
| 1. Impact & Blast Radius | 10 | `eg impact`, `eg callers` | `{"affected_files": [...], "affected_tests": [...]}` | Macro F1 chuẩn hóa đường dẫn (`files` + `tests`; cả hai rỗng = `1.0`) |
| 2. Cross-file Root Cause | 10 | `eg context --body`, `eg callees`, `eg imports` | `{"root_file": "...", "root_symbol": "...", "cause_code": "<closed_enum>"}` | Exact Match bộ 3 đã chuẩn hóa + accuracy từng trường |
| 3. Anti-reinvention (Reuse) | 10 (8+2) | `eg search`, `eg reuse` | `{"reused_symbol": "<qualname\|null>", "code": "..."}` | Binary Pass: `ast.parse` hợp lệ + AST xác nhận gọi đúng helper và không viết lại (hoặc `null` + code hợp lệ với negative control) |
| 4. Persistent Memory | 10 (5+5) | `eg mem query --local`, `eg mem get` | `{"rule_key": "...", "violates_rule": true\|false}` | Exact Match cặp `(rule_key, violates_rule)` |

### Chuẩn hóa trích xuất JSON & Chỉ số tổng hợp
- **Trích xuất JSON an toàn:** Trước `json.loads`, loại bỏ khối `<think>...</think>` và markdown code fence (` ```json ... ``` `); ghi nhận `parse_error_rate` tách biệt khỏi độ chính xác ngữ nghĩa.
- **Paired Score Delta (`pp`):** `score(engram-pack) - score(naive-grep)` ghép cặp theo `sample_id`; báo cáo chênh lệch trung bình theo điểm phần trăm (`pp`), tỷ lệ Thắng/Hòa/Thua (`W/T/L`), và **95% paired bootstrap CI** (bắt buộc khi `N = 10/nhóm`).
- **Input Token Savings (%):** `1 - input_tokens(engram-pack) / input_tokens(naive-grep)`.
- **Cost per Solved Task (`$/pass`):** Tổng chi phí USD / số mẫu đạt (hoặc tổng USD / tổng điểm).
- **Truncation Rate & Parse Error Rate:** Mẫu bị cắt khi `outputTokens >= max_tokens` (proxy không trả `finish_reason`, và `outputTokens` bao gồm cả reasoning tokens).

---

## 3. Quy ước kỹ thuật bắt buộc (Kaggle Benchmarks & Telemetry)

- **Giới hạn token đầu ra:** Mọi lệnh `llm.prompt` bắt buộc truyền `extra_api_params={"max_tokens": MAX_OUTPUT_TOKENS}`: `1024` cho Nhóm 1/2/4, `1536` cho Nhóm 3 (chứa code + reasoning tokens, hiệu chỉnh lại sau smoke test; không hạ dưới `1024` với `gpt-oss-120b`).
- **Local caching & cấu trúc task:** Bật `ENABLE_LOCAL_CACHING=true` khi chạy local; đặt tên tĩnh `@kbench.task(name="engram-eval-bench")`, không đặt thẻ dạng `<tag>` trong docstring, cô lập hội thoại từng dòng bằng `kbench.chats.new(...)`.
- **Hợp đồng quan sát trong `*.run.json`:** Vì `*.run.json` không lưu các cột của `evaluation_data`:
  - Đặt tên chat định danh: `with kbench.chats.new(f"{arm}|{category}|{sample_id}"):` (được lưu vào `conversations[].id`).
  - Hàm task trả về `-> float` (`0.0..1.0`, lưu vào `results[]`).
  - Assertion ghi thẻ chuẩn: `expectation=f"meta={sample_id}|{arm}|{category} score={score:.4f} parse_ok={parse_ok}"`.
- **`SAMPLE_LIMIT` phân tầng (Stratified):** `SAMPLE_LIMIT` giới hạn theo số **mẫu ghép cặp** chia đều 4 nhóm (ví dụ `SAMPLE_LIMIT=8` chạy 2 mẫu/nhóm × 4 nhóm × 2 arms = **16 dòng/calls**), không cắt thô `SAMPLES[:8]`.
- **Kiểm soát quota, riêng tư & token:**
  - Chạy `.venv/bin/kaggle b quota --format json` trước mỗi đợt remote.
  - Chia batch remote `<= $2`/đợt; xác nhận trước khi chạy đợt vượt `$2`.
  - Task mới push mặc định ở trạng thái private; **không** chạy `kaggle b t publish` trong v1 (không thể hoàn tác; nếu publish về sau phải dùng `--no-publish-backing-notebook`).
  - Token proxy hết hạn sau ~2 giờ (HTTP 401 là hết hạn token, không phải hết quota).
  - `.gitignore` chặn `.env`, `.venv/`, `.tmp/`, `*.run.json`, `*.task.json`, `results/`.

---

## 4. Checklist triển khai

### Giai đoạn 1: Chuẩn bị dữ liệu, Ground Truth & Snapshot cục bộ ($0 quota)
- [ ] Chọn 1–2 repo Python công khai giấy phép MIT (50–150 file `.py`), ghi nhận URL + commit SHA; soạn 10 memory notes (gồm ca `--supersedes` và `[stale-ref]`) vào `.engram/memory.db` và bản phẳng `docs/DECISIONS.md`.
- [ ] Chạy `eg --no-journal build` trên repo mục tiêu.
- [ ] Viết `scripts/build_engram_snapshot.py` để:
  - Nạp tập ground truth đã kiểm chứng độc lập.
  - Sinh ngữ cảnh `naive-grep` và `engram-pack` theo mẫu lệnh cố định (cô lập `ENGRAM_GLOBAL_DIR`, truyền `--no-journal`).
  - Xuất báo cáo `$0` **eg Retrieval Ceiling** (recall/precision của `eg` so với ground truth).
  - Đóng gói snapshot (inline `zlib+base64` nếu `<= 200 KB`, hoặc xuất bundle cho Kaggle Dataset) kèm SHA-256.

### Giai đoạn 2: Viết Task & Smoke Test cục bộ (~$0.05 – $0.15)
- [ ] Cài đặt `tasks/engram_eval_bench.py` với 2 arms (`naive-grep`, `engram-pack`), bộ chấm JSON/AST/F1/EM, `SAMPLE_LIMIT` phân tầng và hợp đồng telemetry `*.run.json`.
- [ ] Chạy smoke test 8 mẫu ghép cặp (16 calls) bằng Python trực tiếp (lệnh `kaggle b t run` không có cờ `--local`):
  ```bash
  cd "$KAGGLE_BENCH_DIR"
  SAMPLE_LIMIT=8 ENABLE_LOCAL_CACHING=true .venv/bin/python tasks/engram_eval_bench.py
  ```
- [ ] Chạy kiểm tra `blind` (không context) trên 8 mẫu smoke test để loại trừ rủi ro thuộc lòng.
- [ ] Kiểm tra log & `.run.json`: 0% lỗi JSON parse, 0% mẫu bị cắt (`outputTokens < max_tokens`), xác nhận `summarize_runs.py` đọc đúng `(model, arm, category)` và chênh lệch input token giữa 2 arms hợp lý.

### Giai đoạn 3: Push & Chạy Remote theo đợt (~$3.00 – $6.00)
- [ ] Kiểm tra hạn mức: `.venv/bin/kaggle b quota --format json`.
- [ ] Push task lên Kaggle với `--wait` (CLI dùng `--wait`, không có `-y`; lưu ý `push` chạy toàn bộ 80 dòng validation trên model mặc định — kiểm tra kết quả validation trước để tránh trả tiền chạy lại cùng model):
  ```bash
  .venv/bin/kaggle b t push engram-eval-bench -f tasks/engram_eval_bench.py --wait
  ```
- [ ] Chạy remote theo batch nhỏ (`<= $2`/batch) với các model slug đã xác thực từ `kaggle b t models`:
  ```bash
  # Đợt 1: nhóm model nhỏ + mở (canary)
  .venv/bin/kaggle b t run engram-eval-bench \
    -m gpt-5.4-nano-2026-03-17 \
    -m gpt-5.4-mini-2026-03-17 \
    -m gpt-oss-120b \
    --wait

  # Đợt 2: xác nhận quota < $2/batch trước khi chạy
  # Bỏ -m gemini-3.8-flash nếu validation run khi push đã chạy model này
  .venv/bin/kaggle b t run engram-eval-bench \
    -m gemini-3.8-flash \
    -m claude-sonnet-5-default \
    --wait
  ```
- [ ] Tải toàn bộ kết quả về `results/engram-eval-bench/`:
  ```bash
  .venv/bin/kaggle b t download engram-eval-bench -o results/engram-eval-bench
  ```

### Giai đoạn 4: Tổng hợp & Phân tích lỗi
- [ ] Mở rộng `scripts/summarize_runs.py` để parse `conversations[].id` (`arm|category|sample_id`), `inputTokens`, `outputTokens`, `results`, `assertions`, `cost_usd`; nhóm theo `(model, arm, category)` và xuất `summary.md` gồm: `Score`, `Delta (pp)`, `W/T/L`, `95% Bootstrap CI`, `Input Tokens`, `Token Savings %`, `Cost`, `$/pass`, `Parse Error %`, `Truncated %`.
- [ ] Đối chiếu các mẫu `engram-pack` làm sai với báo cáo `$0` **eg Retrieval Ceiling** từ Giai đoạn 1 để tách riêng **lỗi truy hồi/xếp hạng của `eg`** và **lỗi suy luận/định dạng của LLM**.
- [ ] Quyết định có triển khai **v2 (Multi-turn Tool-use)** trên 15–20 câu khó nhất hay không (chạy sang ngày tiếp theo để không chạm trần `$10`/ngày).

---

## 5. Dự toán AI Quota & Tiêu chí hoàn thành

| Bước | Quy mô | Chi phí ước tính |
| --- | --- | --- |
| Smoke test local + blind probe | 8 cặp (16 calls) + 8 blind calls | $0.05 – $0.15 |
| Validation run khi `push` | 1–2 lần push (80 dòng × model mặc định) | $0.40 – $1.00 |
| Full remote v1 (phần model còn lại) | 4–5 model × 80 dòng (chia batch `<= $2`) | $2.50 – $5.00 |
| **Tổng v1** | **Nằm gọn trong 1 ngày quota ($10/ngày)** | **$2.95 – $6.15** |
| Mở rộng v2 (tùy chọn, ngày sau) | 15–20 mẫu × 2 arms × 3 models (multi-turn) | $3.00 – $6.00 |

### Definition of Done (v1)
- `0%` lỗi hệ thống/JSON parse và `< 2%` mẫu bị cắt output (`truncated`).
- Có bảng đối chiếu đầy đủ 2 arms trên 5 model (kèm `W/T/L` và `95% Bootstrap CI`) lưu tại `results/engram-eval-bench/summary.md`.
- **Ngưỡng chứng minh hiệu quả `engram`:** Cải thiện tối thiểu **+15 pp** F1/Accuracy trung bình ở nhóm *Impact* & *Cross-file Root Cause* (với `W > L`), giảm **40–60% input token**, và hạ rõ rệt `$/pass` trên nhóm model nhỏ (`gemini-3.8-flash`, `gpt-5.4-nano-2026-03-17`, `gpt-5.4-mini-2026-03-17`).
