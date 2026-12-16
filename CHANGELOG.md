# Changelog

All notable changes to teri. 中文在前，English follows each section.

## v0.3.0

### 中文

上下文管理版本。

- 上下文水位：会话列表和预览显示当前上下文占窗口的比例，以及原生压缩次数（读取 Claude 的 usage、Codex 的 `token_count`、OpenCode 的 tokens）。
- 上下文分析（`i` / `teri ctx`）：构成、按工具拆分、最大的几条、可以省下的、压缩记录。
- 压缩时间线：全文里显示三家的原生压缩分隔线和摘要；Claude 的压缩摘要不再被当成你的提问。
- 分级压缩包 L1 / L2 / L3，带预览和前后 token 数（`z` / `teri pack`）：L1 从原生压缩摘要接着压，L2 从工具调用里提取结构化状态，L3 用你自己的 `claude -p` / `codex exec` 写摘要并缓存。
- 按 token 估算预算（中文不再被压得过狠），报错的工具输出会保留；压缩包在后台生成，界面不再卡顿。
- 钉住消息（全文里按 `p`），在压缩包和压缩钩子里都会保留。
- 瘦身后继续：复制出一个把大段工具输出换成一行说明的新会话，原生继续（Claude、Codex；`teri slim`）。
- 压缩策略面板：按项目或全局设置三家的自动压缩和触发点，写入前备份。
- 统一压缩提示词：同一份提示词用于 L3、Claude 压缩钩子和 Codex 的 `experimental_compact_prompt_file`。
- 压缩钩子（Claude、Codex）：压缩前归档并留 L2 检查点，压缩后补回钉住的内容和工作状态。
- 增量归档：只追加的会话只压缩新增部分。
- 新环境变量：`TERI_SUMMARIZER`、`TERI_CLAUDE_WINDOW` / `TERI_CODEX_WINDOW` / `TERI_OPENCODE_WINDOW`。

### English

The context management release.

- Context gauge: the session list and preview show context use as a share of the window, and how often the client compacted (from Claude `usage`, Codex `token_count`, OpenCode `tokens`).
- Context analysis (`i` / `teri ctx`): make-up, per-tool split, largest items, possible savings, compaction history.
- Compaction timeline: native compactions of all three clients appear in the reader as a divider plus summary. Claude's compaction summary is no longer counted as one of your prompts.
- Tiered packs L1 / L2 / L3 with a preview and before/after token counts (`z` / `teri pack`). L1 continues from the native summary, L2 extracts structured state from tool calls, L3 has your own `claude -p` / `codex exec` write a cached summary.
- Token-based budgets (Chinese sessions are no longer cut too hard) and tool outputs with errors are kept. Packs are built in the background, so the UI no longer freezes.
- Pinned messages (`p` in the reader) survive every pack and the compaction hooks.
- Slim and continue: a copy of the session with large tool outputs replaced by one-line notes, resumed natively (Claude, Codex; `teri slim`).
- Compaction policy panel: auto-compaction and trigger points for all three clients, per project or global, with backups.
- One compaction prompt shared by L3, the Claude compaction hook and Codex's `experimental_compact_prompt_file`.
- Compaction hooks (Claude, Codex): archive and an L2 checkpoint before compaction; pins and working state put back afterwards.
- Incremental archives: append-only sessions compress only the new part.
- New environment variables: `TERI_SUMMARIZER`, `TERI_CLAUDE_WINDOW` / `TERI_CODEX_WINDOW` / `TERI_OPENCODE_WINDOW`.

## v0.2.0

### 中文

- 支持 OpenCode：只读打开 `opencode.db`，按项目列出顶层会话，标签 `OC`。
- OpenCode 会话可以查看全文、导出、生成交接包、归档；归档内容与 `opencode session export` 一致。
- 恢复走 `opencode session import`，删除走 `opencode session delete`（删除前先归档）；继续会话用 `opencode --session <id>`。
- 「压缩后转到…继续」现在为每个其他产品各列一项；项目菜单可以新建 OpenCode 会话。
- 暂不支持复制或移动 OpenCode 会话到其他项目。
- 新环境变量：`TERI_OPENCODE_BIN`、`TERI_OPENCODE_DB`。

### English

- OpenCode support: `opencode.db` is opened read-only and top-level sessions are listed by project with an `OC` badge.
- OpenCode sessions can be read, exported, packed and archived. The archive matches `opencode session export`.
- Restore uses `opencode session import` and delete uses `opencode session delete` (after archiving). Resume runs `opencode --session <id>`.
- "Compress and continue in…" now lists every other product, and the project menu can start a new OpenCode session.
- Copying or moving OpenCode sessions to another project is not supported yet.
- New environment variables: `TERI_OPENCODE_BIN`, `TERI_OPENCODE_DB`.

## v0.1.0

### 中文

- 在项目目录里输入 `teri`，即可把该目录加入管理名单并打开界面。
- btop 风格的四面板界面：项目、活动图、会话列表、会话预览；只用方向键、回车和 Esc 就能完成全部操作。
- 会话操作：原生继续、压缩后转到另一个产品继续、压缩后开新会话、导出（Markdown / 原始 JSONL / 交接包）、复制或移动到其他项目、归档、恢复、删除。
- 本地归档：gzip 加 SHA-256 记录，启动时自动归档有新内容的会话；原文件消失后仍可查看、导出和恢复。
- 全文阅读：按轮跳转，可切换是否显示工具调用。
- 导出和交接包都会遮盖 API key、令牌、私钥等密钥。
- 命令行：`add`、`rm`、`ls`、`sessions`、`archive`。

### English

- Type `teri` in a project directory to add it to the list and open the UI.
- A btop-style four-panel UI with projects, an activity chart, the session list and a session preview. The arrow keys, Enter and Esc are enough for everything.
- Session actions: native resume, compress and continue in the other product, compress and start a new session, export (Markdown / raw JSONL / handoff pack), copy or move to another project, archive, restore, delete.
- Local archive: gzip with a SHA-256 record. Sessions with new content are archived on startup, and sessions whose files are gone can still be read, exported and restored.
- A reader that jumps turn by turn and can show or hide tool calls.
- Exports and handoff packs mask secrets such as API keys, tokens and private keys.
- Command line: `add`, `rm`, `ls`, `sessions`, `archive`.
