// GENERATED from integrations/shared/steer.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Host-agnostic steering text and the rules for when to show it. Pure: the adapter decides
// where each string goes. The model is never blocked; it reads one short
// reminder after a discovery command, at most once per quiet window.

import { isCodeLookup } from './ledger.ts'
import type { Entry } from './ledger.ts'

/** System-prompt section: where engram fits, in a few lines. */
export const ROUTING = [
  'engram is available for code navigation in this session (tools named mcp__engram__*; when their schemas are deferred, load them with ToolSearch).',
  '- Before writing a helper: `search`. For callers, blast radius, or symbol body: `callers`, `impact`, `context`, `symbols`.',
  '- After editing code: `reuse` (`deep: true` for semantic/gray-zone arbitration). At task start or before claiming missing auth/env/tool setup: `mem_query`; refresh `[stale-ref]` via `mem_touch` (or CLI `eg mem touch`).',
  '- After a non-obvious fix, user correction, preference, or env/config reminder, persist via `mem_write` (`kind: "directive"` or `"gotcha"`, `global: true`, never secrets; `confirm: true` for `reuse-allow/`).',
  '- Use rg or sed when engram returns nothing, reports the index as stale, or the target is not source code.',
].join('\n')

export const ROUTING_ID = 'engram-sidebar:routing'

/** The section applies only when the model can reach engram: its tools are offered, or ToolSearch can load them. */
export function offersEngram(tools: readonly string[]): boolean {
  return tools.some(name => name.startsWith('mcp__engram__') || name === 'ToolSearch')
}

const RECENT_ENTRIES = 12
const QUIET_SECS = 120
const NAV_EG = new Set(['eg:search', 'eg:callers', 'eg:callees', 'eg:context', 'eg:symbols', 'eg:impact', 'eg:imports'])

export const HINT =
  'engram: `mcp__engram__search` (pass `terms`, not `query`), `callers` and `context` answer this lookup with path:line and caller counts in one call (load them with ToolSearch if deferred). Fall back to the shell only when engram has no answer.'

/** The reminder to attach to a discovery command's result, or null when it would only be noise. */
export function hintAfter(
  ledger: Entry[], lastHint: number, now: number, command: string | undefined,
): string | null {
  if (!isCodeLookup(command)) return null
  if (now - lastHint < QUIET_SECS) return null
  if (ledger.slice(-RECENT_ENTRIES).some(x => NAV_EG.has(x.k))) return null
  return HINT
}

export const DOMAIN_FACETS = ['report', 'design', 'ui', 'code', 'test', 'benchmark', 'schema', 'docs', 'git'] as const

const DOMAIN_PATTERNS: Record<(typeof DOMAIN_FACETS)[number], RegExp> = {
  report: /\b(?:report|summary|memo|dossier|analysis|metrics?|kpi)\b|(?:^|[^\p{L}])(?:báo cáo|tóm tắt|phân tích)(?:$|[^\p{L}])/iu,
  design: /\b(?:design|architecture|spec|layout|palette|tokens?|theme)\b|(?:^|[^\p{L}])(?:thiết kế|kiến trúc|đặc tả|bố cục|bảng màu)(?:$|[^\p{L}])/iu,
  ui: /\b(?:ui|ux|frontend|component|button|modal|sidebar|dashboard|chart|css|html|svg|wcag|accessibility)\b|(?:^|[^\p{L}])(?:giao diện|biểu đồ)(?:$|[^\p{L}])/iu,
  code: /\b(?:code|implement|refactor|function|module|class|bug|fix|rust|typescript|python|script)\b|(?:^|[^\p{L}])(?:hàm|sửa lỗi|lập trình)(?:$|[^\p{L}])/iu,
  test: /\b(?:tests?|testing|pytest|jest|vitest|unit test|assert(?:ion)?|fixture|mock|coverage|cargo test|bun test)\b|(?:^|[^\p{L}])(?:kiểm thử)(?:$|[^\p{L}])/iu,
  benchmark: /\b(?:benchmark|perf|performance|latency|throughput|profil(?:e|ing)|recall|precision|eval)\b|(?:^|[^\p{L}])(?:hiệu năng|đo đạc)(?:$|[^\p{L}])/iu,
  schema: /\b(?:schema|sql|sqlite|database|db|table|column|migration|index|fts5)\b|(?:^|[^\p{L}])(?:cơ sở dữ liệu|bảng(?!\s+màu)|cột)(?:$|[^\p{L}])/iu,
  docs: /\b(?:docs?|documentation|readme|changelog|guide|markdown|comment)\b|(?:^|[^\p{L}])(?:tài liệu|hướng dẫn)(?:$|[^\p{L}])/iu,
  git: /\b(?:git|commit|branch|merge|rebase|pr|pull request|mr|diff|worktree|release)\b|(?:^|[^\p{L}])(?:nhánh)(?:$|[^\p{L}])/iu,
}

/** Match bilingual VN+EN keywords to the 9 canonical directive domain facets. */
export function detectPromptDomains(text: string): string[] {
  const out: string[] = []
  for (const facet of DOMAIN_FACETS) {
    if (DOMAIN_PATTERNS[facet].test(text)) out.push(facet)
  }
  return out
}

const DIRECT_QUESTION_CUE =
  /^\s*(?:why|how|what|where|when|which|who|is|are|does|do(?!\s+not\b)|did|can|could|would|should|tại sao|vì sao|làm sao|làm thế nào)(?:$|[^\p{L}])/iu
const POLITE_TAG_QUESTION =
  /(?:,?\s*|\s+)(?:nhé|nha|nhỉ|mà|rồi mà|cơ mà|được không|ok|okay|please|right|alright|will you)\s*\?+$/iu
const QUESTION_CUE = /(?:^|[^\p{L}])(?:why|how|what|where|tại sao|làm sao|như thế nào)(?:$|[^\p{L}])/iu
const TEMPORAL_CUE =
  /\b(?:from now on|going forward|in future sessions|always remember|never again|make it a rule|do not ever|don't ever|you forgot to\b[\s\S]{1,60}?\bagain)\b|(?:(?:^|[.!;—-]\s*)next time\b|\bnext time[, ]+(?:please|always|never|do not|don't|make sure|remember|use|run|check)\b)|(?:(?:^|[^\p{L}])(?:every time|keep having to)\s+(?:i have to\s+)?remind(?:$|[^\p{L}]))|(?:^|[^\p{L}])(?:từ nay|từ giờ(?!\s+(?:đến|tới|cho đến))|từ sau|về sau|lần sau|luôn nhớ|ghi nhớ là|đừng bao giờ|tuyệt đối đừng|tuyệt đối không|lần nào[\s\S]{0,60}?cũng phải nhắc|nhắc lại(?: lần nữa)?|bạn lại quên|lại quên nữa)(?:$|[^\p{L}])/iu
const PREFERENCE_CUE =
  /\b(?:i prefer|my preference|i don't want you to|i do not want you to|please stop|stop doing)\b|(?:^|[^\p{L}])(?:tôi chuộng|tôi thích|tôi không thích|tôi muốn bạn luôn|gu của tôi|quy tắc của tôi)(?:$|[^\p{L}])/iu
const ENV_REMINDER_CUE =
  /(?:(?:^|[^\p{L}])(?:có|nằm|để|lưu|cài|đã cài|khai báo|set|export)\s+(?:[\s\S]{1,60}?\s+)?(?:trong|ở)\s+(?:~\/|\.[a-z0-9_-]+|[a-z0-9_.-]+\/[a-z0-9_.-]+|keychain|1password|bitwarden|vault|venv|conda|colima|docker)[\s\S]*?(?:mà|rồi mà|cơ mà|rồi đấy|đấy|ấy|nhé)(?:$|[^\p{L}])|\b(?:it'?s|is|are|lives?|stored|configured|installed)\s+(?:already\s+)?in\s+(?:~\/|\.[a-z0-9_-]+|\/[a-z0-9_.-]+|keychain|1password|bitwarden|vault)[\s\S]{0,45}?(?:remember|already|check there|right\?|you know)\b)/iu
const CONTRASTIVE_CUE =
  /(?:(?:^|[^\p{L}])cứ\s+[\s\S]*?rồi mới\s+[\s\S]*?đừng(?:$|[^\p{L}])|(?:^|[^\p{L}])hãy\s+[\s\S]*?đừng\s+(?:trả|đưa|hỏi)(?:$|[^\p{L}])|(?:^|[^\p{L}])nhưng\s+[\s\S]*?phải có\s+[\s\S]*?đừng(?:$|[^\p{L}])|(?:^|[^\p{L}])thay vì\s+[\s\S]*?hãy(?:$|[^\p{L}])|(?:^|[^\p{L}])(?:dùng|chạy|sài|xài)\s+[\s\S]{1,40}?\s+(?:chứ không phải|chứ đừng|thay vì)(?:$|[^\p{L}])|\binstead of\b[\s\S]*?\balways\b|\balways\b[\s\S]*?\b(?:never|don't|do not|before asking)\b|\b(?:don't|do not|never)\s+(?:use|run)\s+[^.?\n]{1,40},\s*(?:use|run|prefer)\b|\b(?:use|run|prefer)\s+[\w./-]+\s+instead of\s+[\w./-]+(?:\b|$))/iu

/** Detect high-precision bilingual VN+EN preference, env-location reminder, or contrastive workflow cues. */
export function hasPreferenceCue(prompt: string): boolean {
  const stripped = prompt.replace(/```[\s\S]*?```/g, ' ').replace(/`[^`]*`/g, ' ').trim()
  if (stripped.length < 12) return false
  if (DIRECT_QUESTION_CUE.test(stripped)) return false
  const hasTemporalOrPersonal =
    TEMPORAL_CUE.test(stripped) || PREFERENCE_CUE.test(stripped) || ENV_REMINDER_CUE.test(stripped)
  const hasContrastive = CONTRASTIVE_CUE.test(stripped)
  if (!hasTemporalOrPersonal && !hasContrastive) return false
  if (!hasTemporalOrPersonal && QUESTION_CUE.test(stripped) && !hasContrastive) return false
  if (stripped.endsWith('?') && !POLITE_TAG_QUESTION.test(stripped)) return false
  return true
}

const PROMPT_STOPWORDS = new Set([
  'the', 'and', 'for', 'with', 'this', 'that', 'from', 'have', 'has', 'are', 'you', 'your',
  'can', 'please', 'help', 'run', 'check', 'fix', 'add', 'update', 'test', 'tests', 'code',
  'file', 'files', 'error', 'build', 'query', 'memory', 'function', 'class', 'script',
  'report', 'design', 'data', 'json', 'text', 'line', 'path', 'user', 'agent',
  'today', 'want', 'need', 'make', 'show', 'tell', 'about', 'hello', 'thanks', 'thank',
  'good', 'morning', 'should', 'would', 'could', 'using', 'into', 'what', 'when', 'where',
  'http', 'https', 'www', 'com', 'org', 'net', 'dev', 'app', 'html',
  'của', 'cho', 'với', 'trong', 'này', 'giúp', 'tôi', 'bạn', 'hãy', 'cần', 'làm', 'xem',
  'chạy', 'sửa', 'thêm', 'tạo', 'những', 'các', 'được', 'không', 'một', 'như', 'khi',
  'rồi', 'nào', 'nhé', 'nha', 'kết', 'nối', 'tải', 'dùng', 'bằng', 'trên', 'dưới', 'nếu',
  'thì', 'vào', 'còn', 'đang', 'nhưng', 'hoặc', 'báo', 'cáo', 'phân', 'tích', 'kiểm', 'thử',
  'hôm', 'nay', 'muốn', 'nâng', 'cấp', 'trang', 'chủ', 'cảm', 'ơn', 'rất', 'nhiều', 'thời',
  'tiết', 'thế', 'biết', 'xong', 'chưa', 'giờ', 'mới', 'tất', 'cả', 'hiện', 'tại', 'giải',
  'pháp', 'tính', 'phần',
])
const TECH_2CHAR_ALLOW = new Set(['s3', 'ci', 'cd', 'k8', 'db', 'go', 'ts', 'js', 'py', 'rs', 'sh', 'ip', 'vm', 'ca', 'pr', 'mr', 'ui', 'ux'])

function scoreEntityToken(rawSeg: string, lower: string, fromRichSpan: boolean): number {
  if (fromRichSpan || /[_-]/.test(rawSeg) || /[A-Z]/.test(rawSeg) || (/[a-z]/i.test(lower) && /\d/.test(lower))) {
    return 3
  }
  if (/^[a-z0-9]+$/.test(lower)) return 2
  return 1
}

/** Extract up to 6 entity-ranked lowercase keywords from a prompt, returning "" on chitchat/generic prose. */
export function extractPromptKeywords(prompt: string): string {
  const stripped = prompt.replace(/```[\s\S]*?```/g, ' ')
  const spans = stripped.match(/`?[\p{L}\p{N}_./-]{2,}`?/gu) ?? []
  const best = new Map<string, { score: number; idx: number }>()
  let seq = 0
  for (const span of spans) {
    const isRich = span.startsWith('`') || span.endsWith('`') || span.includes('/') || /^\.[a-z0-9_-]+/i.test(span)
    const inner = span.replace(/^`+|`+$/g, '')
    for (const part of inner.split(/[/.]+/)) {
      const rawSeg = part.replace(/^[_-]+|[_-]+$/g, '')
      const lower = rawSeg.toLowerCase()
      if (!/[\p{L}\p{N}]/u.test(lower)) continue
      if (lower.length < 3 && !TECH_2CHAR_ALLOW.has(lower)) continue
      if (PROMPT_STOPWORDS.has(lower)) continue
      const score = scoreEntityToken(rawSeg, lower, isRich)
      const prev = best.get(lower)
      if (!prev || score > prev.score) {
        best.set(lower, { score, idx: prev ? prev.idx : seq++ })
      }
    }
  }
  const ranked = [...best.entries()].sort((a, b) => b[1].score - a[1].score || a[1].idx - b[1].idx)
  if (ranked.length === 0 || ranked[0][1].score < 2) return ''
  return ranked.slice(0, 6).map(([tok]) => tok).join(' ')
}

export const DIRECTIVE_CAPTURE_HINT = [
  'engram: user stated a lasting preference or workstation env/auth reminder — persist via `mem_write` (`global: true`).',
  'Use `kind: "directive"` (`DO:`/`AVOID:`) for workflow rules or `kind: "gotcha"` for env/config locations (var names & `source` path only, never secret values).',
].join('\n')

export const WRITE_HINT =
  'engram: you have made multiple code edits and checked `reuse` without recording a project note — if you learned a non-obvious invariant or fix, persist it with `mem_write` (`confirm: true` for `reuse-allow/`), or refresh `[stale-ref]` notes with `mem_touch`.'

/** Fire once per session after >= 3 code edits and >= 1 `eg:reuse` when no `eg:mem_write` occurred. */
export function writeHintAfter(ledger: Entry[], lastWriteHint: number): string | null {
  if (lastWriteHint !== 0) return null
  let edits = 0
  let hasReuse = false
  for (const e of ledger) {
    if (e.k === 'edit' && e.code !== false) edits++
    else if (e.k === 'eg:reuse') hasReuse = true
    else if (e.k === 'eg:mem_write') return null
  }
  return edits >= 3 && hasReuse ? WRITE_HINT : null
}
