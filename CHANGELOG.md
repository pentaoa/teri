# Changelog

All notable changes to teri. 中文在前，English follows each section.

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
