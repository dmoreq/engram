import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  DIRECTIVE_CAPTURE_HINT,
  DOMAIN_FACETS,
  HINT,
  ROUTING,
  WRITE_HINT,
  detectPromptDomains,
  extractPromptKeywords,
  hasPreferenceCue,
  hintAfter,
  offersEngram,
  writeHintAfter,
} from './steer.ts'

test('the routing section names the tools and stays short', () => {
  assert.ok(ROUTING.split('\n').length <= 6)
  for (const word of ['search', 'callers', 'reuse', 'mem_query', 'mem_write', 'directive', 'ToolSearch']) {
    assert.match(ROUTING, new RegExp(word))
  }
})

test('the section applies when engram or ToolSearch is offered', () => {
  assert.equal(offersEngram(['Bash', 'ToolSearch']), true)
  assert.equal(offersEngram(['Bash', 'mcp__engram__search']), true)
  assert.equal(offersEngram(['Bash', 'Read']), false)
})

test('hint appears after discovery when engram was not used lately', () => {
  assert.equal(hintAfter([], 0, 1000, 'rg foo src'), HINT)
  assert.equal(hintAfter([{ t: 1, k: 'discover' }], 0, 1000, undefined), HINT)
})

test('hint is rate limited, skipped near engram use and for non-code targets', () => {
  assert.equal(hintAfter([], 950, 1000, 'rg foo'), null)
  assert.equal(hintAfter([{ t: 1, k: 'eg:search' }, { t: 2, k: 'discover' }], 0, 1000, 'rg foo'), null)
  assert.equal(hintAfter([], 0, 1000, 'rg foo README.md'), null)
  assert.equal(hintAfter([], 0, 1000, 'rg foo node_modules'), null)
  const old = Array.from({ length: 12 }, (_, i) => ({ t: i, k: 'discover' }))
  assert.equal(hintAfter([{ t: 0, k: 'eg:search' }, ...old], 0, 1000, 'rg foo'), HINT)
  // mem_query and build must not suppress navigation steering.
  assert.equal(hintAfter([{ t: 990, k: 'eg:mem_query' }, { t: 991, k: 'eg:build' }], 0, 1000, 'rg foo'), HINT)
})

test('detectPromptDomains matches bilingual VN+EN keywords without false positives', () => {
  assert.equal(DOMAIN_FACETS.length, 9)
  assert.deepEqual(detectPromptDomains('Hãy viết báo cáo phân tích metric và thiết kế bảng màu cho biểu đồ'), ['report', 'design', 'ui'])
  assert.deepEqual(detectPromptDomains('Fix the SQLite schema migration and add a pytest unit test before git commit'), ['code', 'test', 'schema', 'git'])
  assert.deepEqual(detectPromptDomains('Measure benchmark latency in the README docs'), ['benchmark', 'docs'])
  assert.deepEqual(detectPromptDomains('require debug print digital'), [])
})

test('hasPreferenceCue achieves 100% precision and 0% FPR on >= 100 adversarial VN+EN prompts', () => {
  const positives = [
    // EN permanence & personal preference
    'From now on, always run cargo test before replying.',
    'Going forward, put exact file paths in every review.',
    'In future sessions keep summaries under 10 lines.',
    'Always remember to verify schema migrations locally.',
    'Never again silently swallow sqlite errors.',
    'Make it a rule to check clippy with -D warnings.',
    "Don't ever run full test suites during incremental edits.",
    'Do not ever delete untracked user assets.',
    'I prefer concise tables over long paragraphs.',
    'My preference is SVG charts with warm organic colors.',
    "I don't want you to summarize files I didn't ask about.",
    'I do not want you to invent unverified benchmarks.',
    'Please stop using emojis in engineering reports.',
    'Stop doing drive-by refactors outside scope.',
    // EN contrastive + embedded why/how + polite question tag
    'Instead of asking first, always check the schema directly.',
    'Always use bun test and never use jest.',
    'Always explain why a test failed, never just paste raw logs.',
    'Always show how to reproduce the bug, never guess.',
    'Next time, always attach exact metrics before choosing.',
    'From now on, keep diffs under 200 lines, okay?',
    // EN toolchain, infra & env-location reminders (Kaggle, Docker/Colima, uv, SSH/1Password/Keychain, AWS/Terraform, Git/CI)
    'Use uv instead of pip for every Python venv.',
    'Prefer colima instead of docker-desktop on this Mac.',
    "Don't use terraform apply, use terraform plan first.",
    'KAGGLE_API_TOKEN is stored in ~/.zshrc.secrets already.',
    'AWS_PROFILE lives in ~/.aws/config already',
    'SSH key passphrase is stored in 1Password check there.',
    'NPM_TOKEN is configured in keychain already.',
    'Always check git status before running rebase, never force push.',
    // VN permanence, personal preference & contrastive
    'Từ nay hãy luôn chạy kiểm thử trước khi báo xong.',
    'Từ giờ chỉ dùng tiếng Việt cho báo cáo phân tích nhé.',
    'Từ sau nhớ đối chiếu dữ liệu thực nghiệm trước.',
    'Về sau mọi bảng kết quả phải có cột delta.',
    'Lần sau nhớ chạy bench trước khi kết luận.',
    'Luôn nhớ kiểm tra LOC dưới 500 dòng mỗi file.',
    'Ghi nhớ là không bao giờ hardcode đường dẫn tuyệt đối.',
    'Đừng bao giờ bỏ qua peer review khi sửa core.',
    'Tuyệt đối đừng dùng emoji trong báo cáo.',
    'Tuyệt đối không chạy lệnh phá hủy git history.',
    'Tôi chuộng báo cáo dạng bảng ngắn gọn hơn.',
    'Tôi thích biểu đồ trực quan thay vì toàn số.',
    'Tôi không thích câu trả lời dài dòng lan man.',
    'Tôi muốn bạn luôn đưa dẫn chứng đo đạc cụ thể.',
    'Gu của tôi là tối giản nhưng giàu trực quan.',
    'Quy tắc của tôi là test pass hết mới báo cáo.',
    'Cứ sửa code rồi mới chạy test đừng hỏi lại tôi.',
    'Cứ chạy benchmark hết rồi mới báo cáo, đừng hỏi tôi chọn nhé?',
    'Thay vì giải thích dài dòng hãy đưa ra diff luôn.',
    'Dùng uv chứ không phải pip khi cài thư viện Python.',
    'Chạy colima thay vì Docker Desktop trên máy này.',
    'Dùng bun chứ đừng dùng npm cho workspace test.',
    // Env-location reminder cues (VN+EN)
    'có API_TOKEN trong .zshrc.secrets mà?',
    'có KAGGLE_API_TOKEN trong ~/.zshrc.secrets mà?',
    'API_TOKEN của kaggle để trong .zshrc.secrets rồi mà?',
    'Đã cài python 3.12 trong .venv rồi đấy.',
    'Lưu SSH key trong 1Password rồi mà?',
    'Khai báo AWS_REGION ở ~/.aws/config rồi nhé.',
    'Lần nào cũng phải nhắc đọc .zshrc.secrets.',
    'Every time I have to remind you KAGGLE_API_TOKEN is in ~/.zshrc.secrets',
  ]
  const negatives = [
    // Short / code-stripped
    'ok',
    'yes, do it',
    'luôn đi',
    'thanks!',
    '```ts\n// from now on always fail\n```',
    '```bash\n# next time use uv instead of pip\n```',
    'Use `from now on` in the error message.',
    'Check why `tôi chuộng` appears in fixture.json.',
    'Does `always remember` match inside backticks?',
    // Direct technical questions (EN)
    'Why does instead of always fail in this parser?',
    'Why does the cron job fail next time it runs?',
    'How do I prevent sqlite busy errors next time?',
    'How does uv resolve workspace dependencies?',
    'What is the difference between git merge and rebase?',
    'Where is the directive cache stored on disk?',
    'When does WAL checkpoint run in sqlite?',
    'Which table stores FTS5 tokens?',
    'Is cargo clippy enabled in CI?',
    'Are unit tests running in parallel?',
    'Does mem_query support compact mode?',
    'Can we benchmark this query latency?',
    'Should I use bun or node for hook.mjs?',
    'Why is API_TOKEN not loaded from .zshrc.secrets?',
    'How can I mount ~/.ssh inside a docker container?',
    // Direct technical questions & business domain strings (VN)
    'Tại sao hàm này luôn trả về null khi chạy?',
    'Vì sao truy vấn bị chậm vào lần sau?',
    'Làm sao để cấu hình sqlite schema cho nhanh hơn?',
    'Làm thế nào để xuất dữ liệu JSONL từ v5?',
    'Lỗi lọc đơn hàng từ giờ đến 23h bị thiếu bản ghi.',
    'Báo cáo doanh thu từ giờ tới cuối tháng lấy ở bảng nào?',
    'Hàm next_time() trả về timestamp sai múi giờ.',
    'Thêm nút prefer_dark_mode vào trang cài đặt.',
    'Kiểm tra xem từ giờ server có tự restart không?',
    'Vì sao next time lại bị null trong test case này?',
    'Cấu hình timeout cho worker pool là bao nhiêu?',
    'Tìm tất cả caller của hàm resolve_ref_v6.',
    'Kiểm tra xem có lỗi gì trong .env.local không?',
    'File cấu hình nằm trong .config/app.json',
    // Bug reports & neutral file descriptions mentioning .env / ~/.ssh / docker / terraform
    'Bug: container crashes when .env has trailing spaces.',
    'The terraform state file is in infra/prod/terraform.tfstate.',
    'SSH connection to staging timed out reading ~/.ssh/known_hosts.',
    'Docker build failed at step 4 with exit code 137.',
    'Colima VM stopped unexpectedly after macOS sleep.',
    'Pip install fails because pyproject.toml requires python >= 3.11.',
    'Keychain prompt appeared twice during git push.',
    'AWS S3 upload returned 403 Forbidden on bucket policy.',
    'The timeout happens again the next time the CI runner boots.',
    'Hệ thống báo lỗi timeout khi đọc file .env.production.',
    'Thư mục ~/.ssh/config chứa cấu hình host staging.',
    'Báo cáo tuần này tổng hợp từ dữ liệu Q3.',
    'Thiết kế giao diện trang đăng nhập theo spec mới.',
  ]
  assert.ok(positives.length >= 50, `expected >= 50 positives, got ${positives.length}`)
  assert.ok(negatives.length >= 50, `expected >= 50 negatives, got ${negatives.length}`)
  assert.ok(positives.length + negatives.length >= 100)

  let tp = 0
  let fp = 0
  let fn = 0
  for (const p of positives) {
    if (hasPreferenceCue(p)) tp++
    else {
      fn++
      assert.fail(`FN on positive: ${p}`)
    }
  }
  for (const n of negatives) {
    if (hasPreferenceCue(n)) {
      fp++
      assert.fail(`FP on negative: ${n}`)
    }
  }
  const precision = tp / (tp + fp)
  const fpr = fp / negatives.length
  assert.equal(precision, 1.0)
  assert.equal(fpr, 0.0)
  assert.equal(fn, 0)
  assert.equal(DIRECTIVE_CAPTURE_HINT.split('\n').length <= 2, true)
})

test('writeHintAfter fires once after 3 code edits and reuse without mem_write', () => {
  const edits = [
    { t: 1, k: 'edit', code: true },
    { t: 2, k: 'edit', code: true },
    { t: 3, k: 'edit', code: false },
    { t: 4, k: 'eg:reuse' },
  ]
  assert.equal(writeHintAfter(edits, 0), null)
  const threeEdits = [...edits, { t: 5, k: 'edit' }]
  assert.equal(writeHintAfter(threeEdits, 0), WRITE_HINT)
  assert.equal(writeHintAfter(threeEdits, 100), null)
  assert.equal(writeHintAfter([...threeEdits, { t: 6, k: 'eg:mem_write' }], 0), null)
})

test('extractPromptKeywords extracts >= 15 distinctive entity cases and drops VN+EN stopwords', () => {
  // 1. VN filler words dropped, distinctive entities ranked
  assert.equal(extractPromptKeywords('kết nối mcp kaggle tải dataset giúp tôi'), 'mcp kaggle dataset')
  // 2. Pure generic / chitchat returns ""
  assert.equal(extractPromptKeywords('fix the test error in this file'), '')
  assert.equal(extractPromptKeywords('hôm nay thời tiết thế nào'), '')
  assert.equal(extractPromptKeywords('cảm ơn bạn rất nhiều'), '')
  // 3. CLI flag `--platform` strips leading dashes -> `platform`
  assert.equal(extractPromptKeywords('docker --platform linux/amd64'), 'linux amd64 docker platform')
  // 4. Dotfile / env path splits cleanly
  assert.equal(extractPromptKeywords('xem KAGGLE_API_TOKEN trong ~/.zshrc.secrets giúp tôi'), 'kaggle_api_token zshrc secrets')
  // 5. URLs drop protocol/TLD noise and keep distinctive host/path
  assert.equal(extractPromptKeywords('fetch https://api.github.com/repos/foo/bar'), 'api github repos foo bar fetch')
  // 6. 2-char tech acronyms allowed (`s3`, `db`, `ci`, `ui`, `pr`)
  assert.equal(extractPromptKeywords('upload artifact to s3 from ci'), 's3 upload artifact ci')
  assert.equal(extractPromptKeywords('check db migration before pr'), 'db migration before pr')
  // 7. Non-allowlisted 2-char words dropped
  assert.equal(extractPromptKeywords('go to an id on ui'), 'go ui')
  // 8. Max 6 tokens cap
  const capped = extractPromptKeywords('alpha bravo charlie delta echo foxtrot golf hotel')
  assert.equal(capped.split(' ').length, 6)
  assert.equal(capped, 'alpha bravo charlie delta echo foxtrot')
  // 9. Rich/camelCase/snake_case tokens rank ahead of plain lowercase words
  assert.equal(extractPromptKeywords('please inspect myFunc and snake_case_var today'), 'myfunc snake_case_var inspect')
  // 10. Code-fenced blocks are stripped
  assert.equal(extractPromptKeywords('check\n```ts\nconst ignoredToken = 1\n```\nfor realToken'), 'realtoken')
  // 11. Mixed VN + backticked identifier
  assert.equal(extractPromptKeywords('hãy xem hàm `resolve_ref` giúp tôi'), 'resolve_ref hàm')
  // 12. Alphanumeric-with-digit token (`es2022`) ranks ahead of plain words
  assert.equal(extractPromptKeywords('port es2022 sshuttle staging'), 'es2022 port sshuttle staging')
  assert.equal(extractPromptKeywords('port 5433 sshuttle staging'), 'port 5433 sshuttle staging')
})
