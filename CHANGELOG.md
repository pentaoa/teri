# Changelog

All notable changes to teri. 中文在前，English follows each section.

## v1.4.0

### 中文

- 升级为「单一最高保真路径」跨客户端交接：不增加档位选择负担，按目标客户端能力自动走保真度最高的通道。
  - **Codex / Claude Code / OpenCode** 改为**原生多轮转录**（直接写入目标端原生多轮会话并注册索引，磁盘零 `.md` 残留，打开即直接续聊，无需首轮读文件；OpenCode 导入默认走 `--standalone` 避免后台服务句柄阻塞）。
  - **Antigravity / Gemini CLI** 保持单文件私有目录通道，识别 1M 上下文窗口将预算上限放宽至 150k token，并自动清理超 7 天过期交接目录。
- 解决超长会话的工具突发预算饥饿：连续工具调用自动折叠为单行摘要（保留报错与改动文件），装填时严格优先保留真实人机对话；自动识别实际操作仓库目录并校准末轮对话时间戳。5 天 897 条消息、5,923 次工具调用的实测会话跨端保留率从 8.1% 提升至 100%。
- 新增 `teri handoff <会话ID> <目标客户端>` 子命令，并在 `teri pack` 支持可选 `--to <目标客户端>`。

### English

- Single highest-fidelity path for cross-client handoffs with zero extra mode selection:
  - **Codex, Claude Code and OpenCode** now receive **native multi-turn session conversions** directly in each client's native format (leaving zero `.md` pack files on disk and resuming directly into real multi-turn chat without a file-reading turn; OpenCode imports use `--standalone` to avoid lingering background-service pipe handles).
  - **Antigravity and Gemini CLI** retain a single self-contained `handoff.md` inside a private directory, scale budgets to their 1M context window (up to 150k tokens) and automatically prune stale transfer directories older than 7 days.
- Eliminated tool-burst budget starvation on long sessions: consecutive tool calls fold into compact one-line summaries (preserving errors and modified file hints), real dialogue is packed strictly ahead of tool summaries, and headers infer the active working repository and align end timestamps to the last real dialogue turn—lifting 5-day cross-agent dialogue retention from 8.1% to 100% (897/897).
- Added `teri handoff <session-id> <target>` and optional `--to <target>` on `teri pack`.

## v1.3.0

### 中文

- 新增 Windows（`x86_64-pc-windows-msvc`）原生支持与预编译 `.zip` 发布包。适配 Windows 文件锁、本地时区、扩展长度路径前缀（`\\?\`）、`file:///` 工作区 URI、编辑器调用，以及 `.cmd` 命令包装和 Codex 桌面版（WindowsApps）内置 `codex.exe` 的自动发现。
- 升级多模态与超大日志的「瘦身后继续」（`teri slim`）：改为按行流式读写（GB 级日志无需整文件载入内存），除大段工具输出外还会剥离 `input_audio`、`input_image`、扩展内联图片以及 Codex `compacted` 快照 `replacement_history` 中残留的二进制载荷，保持 `replacement_history_metadata` 对齐与远端加密摘要完整，并通过本机 `codex app-server` 自动注册新会话索引。
- 改进 Codex 上下文分析（`i` / `teri ctx`）：快速跳过已被覆盖的旧 `compacted` 快照，解析活跃快照中保留的历史构成、嵌套 `latest_token_usage_record` 压缩前用量与内联音画浪费提示。
- 同客户端开新 Codex 会话与合并交接也支持经 `codex app-server` 直接载入交接包；清理交接摘录中的附件头部包装与子代理加密载荷噪音。

### English

- Native Windows (`x86_64-pc-windows-msvc`) support and prebuilt `.zip` release archives, including Windows file locking, local time zones, verbatim path prefix (`\\?\`) normalization, `file:///` workspace URIs, editor/pager fallbacks, `.cmd` CLI shims and automatic discovery of `codex.exe` bundled inside Codex Desktop (`WindowsApps`).
- Multimodal and streaming upgrades for `teri slim`: line-by-line streaming I/O handles multi-GB transcripts with minimal memory, strips inline `input_audio`, `input_image`, extension base64 images and binary blobs retained inside Codex `compacted` `replacement_history` snapshots while preserving `replacement_history_metadata` alignment and encrypted summaries, and registers cloned threads in the Codex desktop index via `codex app-server`.
- Faster, deeper Codex context analysis (`i` / `teri ctx`): skips superseded historical `compacted` lines, accounts for items retained in the active snapshot, reads nested `latest_token_usage_record` pre-compaction token counts and highlights retained inline media bloat.
- Same-client Codex restarts and merged handoffs now also load packs directly via `codex app-server`, and handoff excerpts strip attachment boilerplate headers and encrypted subagent payloads.

## v1.2.0

### 中文

- 支持读取 Gemini CLI 和 Antigravity 的本地会话。可搜索正文、查看占用、导出 Markdown、生成交接包，在已安装的命令行客户端继续或接收交接。两类客户端的原始记录均只读。
- 选中会话按回车，选择「转到 Gemini 继续」或「转到 Antigravity 继续」。预览确认后，teri 只把本次交接包所在的独立目录添加到目标工作区。
- Antigravity 只有索引的记录会单独标明。App 和 IDE 的记录请在原应用继续。用 `teri sessions --all` 查找未关联项目的记录。

### English

- Browse Gemini CLI and Antigravity sessions, search messages, inspect storage, export Markdown and create handoff packs. Installed CLIs can resume sessions and receive handoffs. teri reads both clients’ original records without modifying them.
- Press Enter on a session and choose Gemini or Antigravity as the destination. Once you confirm the preview, teri adds a private directory containing only that handoff pack to the target workspace.
- Index-only Antigravity records are marked in the list. Resume App and IDE sessions in the original application. Run `teri sessions --all` to find recordings without a registered project.

## v1.1.0

### 中文

- 交接只保留原来的 L1。选中会话按 `t` 预览，按回车转交，按 `e` 可先编辑。按 `z` 再回车只保存交接包。预览、合并和压缩前保存的交接包都在本地生成。
- 在 Claude Code 和 Codex 之间转交时，teri 尝试沿用原生标题。Codex 支持直接载入时会把交接包写入新会话，遇到不支持该功能或提前关闭连接的客户端，会提示通过文件交接。原会话保持不变。
- 交接预览只生成一份内容，优先保留用户的更正、限制、关键决定和部分测试结果。长消息截短前先遮盖可识别的密钥，编辑后再次检查。保存后文件若被改动，需要重新核对。
- 旧脚本可以继续使用 `--level 1`。`--level 2` 和 `--level 3` 会提示改用默认交接包，生成时不会调用模型。已有交接文件和摘要缓存保留在磁盘上。

### English

- Handoffs now use a single local format based on the previous L1. Press `t` to preview, optionally `e` to edit, then Enter to transfer. Press `z` then Enter to save a pack. Merged sessions and pre-compaction checkpoints use the same format.
- Transfers between Claude Code and Codex try to keep the original native title. Codex loads the pack into a new thread when supported and falls back to a file if the client lacks support or closes the connection early. The original session stays intact.
- Previews build one pack and prioritize corrections, constraints, decisions and selected test results. teri masks recognizable secrets before shortening long messages and checks edited packs again. Files changed after preview require another review.
- Older scripts can still pass `--level 1`. Passing `--level 2` or `--level 3` prints a warning and generates the same local pack without calling a model. Existing files and cached summaries remain on disk.

## v1.0.0

### 中文

- 在会话列表按 `b` 查看占用最大的对话，再按一次恢复时间排序。右下角分开显示原生数据和当前归档的大小。OpenCode 的占用按消息和内容字节数估算。
- 预览移到后台，快速滚动时跳过中间项。普通日志从末尾分块读取，最近 16 个预览可复用。
- 在项目菜单查看「空间用量」，或运行 `teri sessions --sort size`。按 `d` 手动清理前会显示明细，确认后保留可恢复的归档。`teri prune --max-size 2G --days 30` 只预览，加 `--yes` 才执行。
- 删除前核对原文件和压缩归档。会话发生变更、OpenCode 导出不完整或仍有子会话时停止删除。
- 提供 Linux 和 macOS 的 x86_64、ARM64 预编译包及 `SHA256SUMS`。解压后把 `teri` 放到 PATH 中的目录即可。Linux 使用 musl，macOS 的 ARM64 包适用于 Apple 芯片。

### English

- Press `b` to bring the largest sessions to the top. The preview shows native and archived sizes separately. OpenCode sizes are estimates.
- Previews load in the background, skip intermediate selections and reuse the last 16 results. Plain logs are read backwards in blocks.
- Inspect storage in the project menu or with `teri sessions --sort size`. Press `d` to review a session before removing its native copy. The archive remains available for recovery. `teri prune --max-size 2G --days 30` previews cleanup until you add `--yes`.
- Verify the source and compressed archive before deletion. Skip changed sessions, incomplete OpenCode exports and OpenCode parents with live children.
- Download a Linux or macOS build for x86_64 or ARM64, verify it against `SHA256SUMS`, extract it and place `teri` on your PATH. Linux builds use musl. For Apple silicon, choose aarch64-apple-darwin.

## v0.4.0

### 中文

原则：能用各家原生的就用原生的，teri 只补它们没有的。

- 读到了之前漏掉的会话：Codex 压缩的 `.jsonl.zst` 和 `codex archive` 归档的会话（继续前先 `codex unarchive`）；Claude 子代理、Codex 子线程和自动审批会话、OpenCode 子会话，挂在父会话下面（⑂n）。
- 交接包不再经过命令行参数：Claude 用原生的 `--append-system-prompt-file`，Codex / OpenCode 收到文件路径自己读。
- 分叉（全文里按 `f` / `teri fork`）：OpenCode 用 `session.fork`，最后一轮用 `claude --fork-session` / `codex fork`，中途分叉写截断副本。
- 多会话合并交接（空格多选 / `teri pack <ID> <ID>...`）；交接前用 `$EDITOR` 修改（压缩预览里按 `e`）；交接包按目标产品窗口封顶（`TERI_PACK_PCT`）。
- OpenCode 压缩插件：原生 `compaction` 钩子里归档、留检查点，并把统一提示词、钉住内容和工作状态交给摘要模型。
- `teri statusline`：Claude 状态栏显示水位和压缩次数，快到压缩点时提醒；压缩策略面板可一键安装，也可设置 Claude 的 `cleanupPeriodDays`。
- 全文搜索（`S` / `teri grep`）、改名写回各家自己的标题（`teri rename`）、星标（`s`）和备注。
- `teri stats`：各客户端的会话、消息、token（含子代理）和 OpenCode 记录的费用；`teri prune --days N`：归档后清理旧会话。
- 项目记忆：从最近的会话提炼项目简报写进 `AGENTS.md` 的 teri 区块，并在 `CLAUDE.md` 加 `@AGENTS.md`，三家读同一份（`teri brief` / `teri memory`）。
- 新环境变量：`TERI_PACK_PCT`、`TERI_STATUSLINE_WARN`。

### English

Rule: use each client's native mechanism wherever one exists; teri only fills the gaps.

- Sessions that were missing: Codex `.jsonl.zst` files and sessions archived with `codex archive` (resuming runs `codex unarchive` first); Claude subagents, Codex sub-threads and auto-review sessions, and OpenCode child sessions now hang under their parent (⑂n).
- Pack text no longer goes on the command line: Claude reads it with its native `--append-system-prompt-file`; Codex / OpenCode read the file themselves.
- Fork (`f` in the reader / `teri fork`): OpenCode `session.fork`; at the last turn `claude --fork-session` / `codex fork`; mid-way, a truncated copy.
- Merged hand-offs (mark with Space / `teri pack <id> <id>...`), editing a pack in `$EDITOR` before hand-off (`e` in the preview), and packs capped by the receiving product's window (`TERI_PACK_PCT`).
- OpenCode compaction plugin: archives and checkpoints in the native `compaction` hook and hands the shared prompt, pins and working state to the summarizer.
- `teri statusline`: context gauge and compaction count in Claude's status line, with a nudge near the compaction point; installable from the policy panel, which can also set Claude's `cleanupPeriodDays`.
- Full-text search (`S` / `teri grep`), renames written to each client's own title (`teri rename`), stars (`s`) and notes.
- `teri stats`: sessions, messages, tokens (subagents included) and OpenCode's recorded cost per client; `teri prune --days N`: archive, then clean up old sessions.
- Project memory: a brief distilled from recent sessions goes into a teri block in `AGENTS.md`, and `CLAUDE.md` gets `@AGENTS.md`, so all three read the same file (`teri brief` / `teri memory`).
- New environment variables: `TERI_PACK_PCT`, `TERI_STATUSLINE_WARN`.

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
