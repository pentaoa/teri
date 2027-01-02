<h1 align="center">teri</h1>

<p align="center">
  <strong>简体中文</strong> &nbsp; / &nbsp; <a href="README.en.md">English</a>
</p>

<p align="center">
  <strong>Claude Code、Codex、OpenCode、Gemini CLI 与 Antigravity 的本地会话管家</strong>
</p>

<p align="center">
  <code>teri</code> 在 btop 风格的终端界面里按项目整理会话。用方向键浏览，按回车可以继续、交接或导出会话。已归档的会话丢了原文件也能找回。
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20arm64-20252B?style=flat-square" alt="Linux x86_64 / arm64">
  &nbsp;
  <img src="https://img.shields.io/badge/macOS-supported-20252B?style=flat-square" alt="macOS">
  &nbsp;
  <img src="https://img.shields.io/badge/Windows-x86__64-20252B?style=flat-square" alt="Windows x86_64">
  &nbsp;
  <img src="https://img.shields.io/badge/Rust-stable-20252B?style=flat-square" alt="Rust stable">
  &nbsp;
  <img src="https://img.shields.io/badge/TUI-Ratatui-FFA4A4?style=flat-square&amp;labelColor=20252B" alt="Ratatui TUI">
  &nbsp;
  <img src="https://img.shields.io/badge/Agents-Claude%20Code%20%7C%20Codex%20%7C%20OpenCode%20%7C%20Gemini%20CLI%20%7C%20Antigravity-BADFDB?style=flat-square&amp;labelColor=20252B" alt="Claude Code / Codex / OpenCode / Gemini CLI / Antigravity">
  &nbsp;
  <img src="https://img.shields.io/badge/License-MIT-20252B?style=flat-square" alt="MIT License">
</p>

<p align="center">
  <a href="#快速开始"><strong>开始使用</strong></a> &nbsp; / &nbsp;
  <a href="docs/使用说明.md">使用说明</a> &nbsp; / &nbsp;
  <a href="#显示内容">功能一览</a> &nbsp; / &nbsp;
  <a href="#快捷键">快捷键</a>
</p>

<br>

<p align="center">
  <img src="assets/teri-hero.png" alt="teri 界面：项目列表、会话列表、活动图和会话预览" width="100%">
</p>

<p align="center">
  <sub>截图使用虚构的演示会话</sub>
</p>

---

> [!IMPORTANT]
> **数据与权限** 归档、搜索和生成交接包都在本机完成。确认交接后，目标客户端会收到预览中的内容。生成项目简报会调用你配置的模型客户端。删除原生会话前会先归档并校验。

## 快速开始

支持 Linux、macOS（x86_64、ARM64）和 Windows（x86_64）。可以搭配 [Claude Code](https://docs.anthropic.com/en/docs/claude-code)、[Codex CLI](https://github.com/openai/codex)、[OpenCode](https://opencode.ai)、[Gemini CLI](https://geminicli.com/docs/cli/cli-reference/) 或 [Antigravity CLI](https://antigravity.google/docs/cli/conversations/) 使用。日常用法见 [使用说明](docs/使用说明.md)。

**直接安装**  从 [GitHub Releases](https://github.com/pentaoa/teri/releases/latest) 下载对应的安装包和 `SHA256SUMS`。Linux 选 `unknown-linux-musl`（`.tar.gz`），macOS 选 `apple-darwin`（`.tar.gz`），Windows 选 `x86_64-pc-windows-msvc`（`.zip`）。Apple 芯片和其他 ARM64 机器选 `aarch64`，Intel 或 AMD 机器选 `x86_64`。核对 SHA-256 后解压，将其中的 `teri`（Windows 为 `teri.exe`）放到 PATH 里的目录，运行 `teri --version` 检查。Windows 下会自动识别 `.cmd` 命令包装与 Codex 桌面版内置的 `codex.exe`。

**从源码安装**  需要 Rust 稳定版和 C 编译器。

```bash
git clone https://github.com/pentaoa/teri.git
cd teri
cargo install --path . --locked
```

进入任意项目目录，输入 `teri`：这个目录会加入管理名单，同时打开界面，并选中这个项目。已经在名单里的目录（包括它的子目录）不会重复加入。会话按记录里的工作目录归到项目，取包含它的最深一层已管理目录。

首次打开时，teri 在后台扫描本机会话，自动归档已管理项目中的 Claude Code、Codex 和 OpenCode 会话。之后只归档有变化的会话。

运行 `teri --version` 可查看已安装版本。

> [!NOTE]
> 继续会话或开新会话时，teri 会先把终端交给对应客户端，等它退出后再回到原来的界面，并重新扫描。按 <kbd>q</kbd> 或在最外层按 <kbd>Esc</kbd> 退出，不留任何进程。

### Gemini CLI 和 Antigravity

- 选中 Gemini CLI（`GM`）或 Antigravity CLI（`AG`）会话，按 `c` 运行 `gemini --resume <id>` 或 `agy --conversation <id>`。Antigravity App 和 IDE 的记录也标为 `AG`，请在原应用中继续。
- 安装 `gemini` 或 `agy` 后，按回车可选「转到 Gemini 继续」或「转到 Antigravity 继续」。确认预览后，teri 只把本次交接包所在的独立目录加入目标工作区。文件访问仍按客户端的权限设置处理。
- teri 对这两类记录只读。有正文就能搜索、导出 Markdown 和交接。归档和清理会跳过它们，改名、分叉、复制、移动、瘦身和原始格式导出也不可用。
- 找不到会话时，用 `teri sessions --all` 查看未关联项目的记录。有正文的会话可用 `teri pack <ID>` 生成交接包。详见[读取范围](docs/使用说明.md#gemini-cli-和-antigravity)。

## 显示内容

| 视图 | 内容 |
| --- | --- |
| **项目** | 已管理目录、会话数和归档状态（● 无待归档会话 / ◐ 有新内容 / – 只有只读会话） |
| **活动** | btop 风格的柱状图，显示所选项目近 N 天每天的消息数，宽度随窗口自适应 |
| **会话** | `CL` / `CX` / `OC` / `GM` / `AG` 标签、标题、消息数、上下文水位（`▰▰▰▱▱ 72%`，⟳n 表示已原生压缩 n 次）、最近更新、占用（原生数据加当前归档）和归档状态；Claude 标题依次取自定义标题、AI 标题、第一条提问，Codex 标题取线程名，OpenCode 标题取会话标题 |
| **预览** | 所选会话的模型、分支、工具调用次数、当前上下文用量和压缩次数，以及最近几轮对话。底边列出原生、归档和合计大小 |
| **全文** | 完整对话，按轮跳转，可切换是否显示工具调用和输出；原生压缩显示为分隔线和摘要；按 <kbd>p</kbd> 钉住消息 |
| **操作菜单** | 按回车可以继续会话、分析上下文、交接、瘦身、导出、复制、移动、归档、恢复或删除会话 |

<p align="center">
  <img src="assets/teri-menu.png" alt="teri 会话操作菜单" width="100%">
</p>

## 上下文管理

用 `t` 交接会话，用 `z` 只生成交接包。两种操作都会先打开预览。项目菜单可以配置 Claude Code、Codex 和 OpenCode 的自动压缩。

| 功能 | 做什么 |
| --- | --- |
| **上下文水位** | 读取客户端自己记录的 token 用量（Claude 的 usage、Codex 的 `token_count`、OpenCode 的 tokens），在列表里显示占窗口的比例 |
| **上下文分析** | 按 <kbd>i</kbd>：当前上下文由什么构成（工具输出、工具调用、思考、图片与附件、注入的指令…），包括 Codex `compacted` 压缩快照里保留的历史记录；按工具拆分，列出最大的几条，并提示反复读取的文件、超大输出和残留的内联音画载荷 |
| **压缩时间线** | 识别三家的原生压缩记录（Claude 的 `compact_boundary`、Codex 的 `compacted`、OpenCode 的 `compaction`），在全文里显示压缩前的 token 数和摘要 |
| **交接包** | 包含钉住的内容、最近可读的原生摘要和对话正文；连续工具调用自动折叠为摘要行，真实对话优先装填，预览显示估算 token 数与保留/截短段数 |
| **钉住消息** | 在全文里按 <kbd>p</kbd>，把当前消息加入交接包。压缩钩子也会使用钉住的内容 |
| **瘦身后继续** | 流式复制出一个新会话，把超过 1.5k token 的工具输出和内联音频/图片二进制载荷（含 Codex `compacted` 快照内保留的记录）换成一行说明，其余对话与加密摘要原样保留，自动注册桌面索引后原生继续；原会话不动（Claude、Codex） |
| **压缩策略** | 在项目菜单的「压缩策略…」里按项目或全局设置自动压缩开关和触发点。写配置前先备份 |
| **统一压缩提示词** | Claude 和 OpenCode 的压缩钩子、Codex 的 `experimental_compact_prompt_file` 可共用 `~/.local/share/teri/compact-prompt.md` |
| **压缩钩子** | 安装 `PreCompact` 和 `SessionStart(compact)` 钩子。压缩前完整归档并保存交接包作为检查点，压缩后补回钉住的内容、待办和改动列表 |
| **OpenCode 压缩插件** | 一键安装 `.opencode/plugins/teri.js`，用 OpenCode 原生的 `compaction` 钩子：压缩前归档、留检查点，并把统一提示词、钉住的内容和工作状态交给 OpenCode 的摘要模型 |
| **Claude 状态栏** | `teri statusline` 接到 Claude 原生的 `statusLine`：显示水位、压缩次数，快到压缩点时提醒（阈值 `TERI_STATUSLINE_WARN`，默认 80%） |
| **交接预算** | 默认约 30,000 token。按目标客户端真实窗口的 15% 动态调整（`TERI_PACK_PCT` 可调）：Codex 上限 45k、Antigravity / Gemini（1M 窗口）上限 150k |
| **交接前修改** | 预览里按 <kbd>e</kbd> 编辑，保存退出后核对内容，再按回车确认 |
| **从任意一轮分叉** | 全文里按 <kbd>f</kbd>：保留到当前这一轮，分出一个新会话继续。OpenCode 用自己的 `session.fork`；在最后一轮分叉时 Claude 用 `--fork-session`、Codex 用 `codex fork`；中途分叉时 teri 复制出截断的新会话 |
| **合并会话** | 在会话列表用空格多选，按回车选择合并。每个会话按相同规则摘录对话，共用交接包预算 |
| **跨客户端交接** | 原会话保留，每条路径默认走最高保真单一通道：转到 Codex / Claude Code / OpenCode 时直接原生转录为多轮会话（零 `.md` 残留，打开直接续聊）；转到 Antigravity / Gemini 时写入单个高保真私有交接文件并自动清理 7 天前旧目录 |

<details>
<summary>三家压缩设置对照</summary>

| 设置 | Claude Code | Codex | OpenCode |
| --- | --- | --- | --- |
| 本项目 | `.claude/settings.local.json` | `.codex/config.toml`、`.codex/hooks.json`（需信任项目） | `opencode.json` |
| 全局 | `~/.claude/settings.json` | `~/.codex/config.toml`、`~/.codex/hooks.json` | `~/.config/opencode/opencode.json` |
| 自动压缩开关 | `autoCompactEnabled` | — | `compaction.auto` |
| 触发点 | `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE`（写在 `env`） | `model_auto_compact_token_limit` | `compaction.buffer` |
| 压缩提示词 | `PreCompact` 钩子的输出 | `experimental_compact_prompt_file` | 插件在 `compaction` 钩子里加到摘要模型的系统提示 |
| 压缩钩子 | `PreCompact`、`SessionStart` | `PreCompact`、`SessionStart`（首次需在 Codex 里用 `/hooks` 信任） | `.opencode/plugins/teri.js`（全局为 `~/.config/opencode/plugins/`） |
| 会话保留 | `cleanupPeriodDays`（默认 30 天后自动删除） | — | — |
| 状态栏 | `statusLine` → `teri statusline` | 用 Codex 自带的 | — |

</details>

### 工程案例：多模态巨型会话瘦身与恢复

在包含大量截图、立绘或音频切片的多模态长会话中，Codex 的每次远端压缩（`compacted` 记录）都会把保留下来的 `replacement_history`（与 `replacement_history_metadata` 一一对应）连同其中的 base64 `input_audio` / `input_image` 块整行落盘。经过几十次压缩后，单个 JSONL 会话文件会膨胀到数 GB，而最后一条活跃 `compacted` 快照本身仍可能携带数十到上百 MB 的二进制载荷。一旦上下文再次逼近窗口上限，每次发言前触发的远端预压缩都要通过 WebSocket 重传近百 MB 数据，极易陷入 300 秒流式超时死循环。

<p align="center">
  <img src="assets/case-slim.png" alt="teri 多模态巨型会话瘦身与原生压缩恢复实测" width="100%">
</p>

上表对应两条真实多模态长会话的本地诊断与恢复实测：

- **定位根因（`teri ctx`）** 跳过已被覆盖的历史旧快照，只解析最后一条活跃 `compacted` 快照与后续对话：在 2.26 GB 的会话 A（41 次压缩、3,675 次工具调用）中定位到单行 98.7 MB 的活跃快照（含 173 段内联音频/图片）；在 1.31 GB 的会话 B（31 次压缩）中定位到 38.7 MB 的活跃内联音画与 73k token 的脚本输出噪音。
- **流式瘦身（`teri slim`）** 按行流式写出新会话（原文件不改），剥离内联音频/图片二进制块与超过 1.5k token 的大段工具输出，保留全部提问、短文本输出、远端加密摘要以及 `replacement_history_metadata` 的 1:1 长度对齐，并通过本机 `codex app-server` 注册到桌面索引。会话 A 的活跃快照从 **98.7 MB 降至 1.2 MB（-98.8%）**，耗时 4.0 秒；会话 B 全量二进制载荷清零，文件从 **1.31 GB 降至 137 MB（-89.8%）**，耗时 2.7 秒。
- **原生压缩与备选交接** 瘦身副本恢复了轻量的上传体积，随后执行 Codex 原生压缩均一次通过（零重试）：会话 A 从 **245k / 258k（94%）降至 37k（14%）**，会话 B 从 **151k / 258k（58%）降至 40k（15%）**。若希望直接在全新线程或跨客户端继续，`teri pack` 也能在约 2.8 秒内从 GB 级原始日志提炼出约 **29k token** 的本地交接包。

### 跨客户端单一最高保真交接实测

针对跨度 5 天、37 次密文压缩、包含 897 条人机对话与 5,923 次工具调用的真实 Codex 会话（154.7 MB）与 8.7 MB 多轮 Antigravity 会话，对比 `v1.3.0`（原始工具行混排 + 30k 硬封顶）与 `v1.4.0`（连续工具折叠 + 对话优先装填 + 1M 窗口动态预算 + 可写端原生多轮转录）：

<p align="center">
  <img src="assets/eval-handoff.png" alt="teri 跨客户端单一最高保真交接多维评测" width="100%">
</p>

- **消除跨天断层（Codex → Antigravity）**：`v1.3.0` 因 5,923 条工具脚本行挤占预算导致中间连续 3 天（666 条消息）完全失忆，总保留率仅 **8.1%（73/897）**；`v1.4.0` 在 **0.93 秒**内生成单个 416 KB 高保真交接文件，保留 **897/897（100.0%，0 截短）**，自动识别实际工作仓库并准确通过首日与末日实机模型召回验证。
- **零 MD 残留的原生多轮转录（Codex / Claude Code / OpenCode）**：`Antigravity → Codex`（2.36 秒，9 轮 / 18 UI 项，6.4 秒免读文件直接召回）、`Codex → OpenCode`（2.84 秒，46 轮 / 92 消息原生入库）、`Antigravity → Claude Code`（0.14 秒，9 轮 `parentUuid` 链表）与 `Codex → Codex`（3.17 秒，56 轮 / 112 项，体积压缩 **-99.7%**）均直接生成目标端原生会话，不遗留中间 `.md` 文件。

## 会话与项目

| 功能 | 做什么 |
| --- | --- |
| **子代理会话** | Claude 的 `subagents/`、Codex 的子线程和自动审批（guardian）会话、OpenCode 的子会话，都挂在父会话下面（列表里显示 ⑂n，菜单里查看），不再混在列表里 |
| **Codex 压缩和归档的会话** | 读取 Codex 自己压缩的 `.jsonl.zst` 和 `codex archive` 归档的会话；继续时先用 `codex unarchive` 恢复 |
| **全文搜索** | 按 <kbd>S</kbd>：在本项目所有会话的对话、工具调用和输出里搜，回车跳到原文那一条；命令行用 `teri grep` |
| **改名** | 写回各家自己的标题：Claude 的 `custom-title` 记录（和 `/rename` 一样）、Codex 的 `session_index.jsonl`、OpenCode 的 `session.update` |
| **星标和备注** | <kbd>s</kbd> 加星标，菜单里写备注；只存在 teri 里。列表搜索 `★` 只看星标 |
| **用量统计** | `teri stats`：各客户端的会话、消息、输入 / 缓存 / 输出 token（含子代理）、OpenCode 自己记的费用、近 14 天走势、最耗 token 的会话 |
| **清理** | `teri prune --days N`：N 天没动过的会话先完整归档、核对，再从原位置删除；默认只列出 |
| **项目记忆** | 项目菜单 →「项目记忆…」：用你自己的 claude / codex 从最近的会话提炼项目简报，预览后写进 `AGENTS.md` 的 teri 区块（Codex、OpenCode 原生读取）；再一键在 `CLAUDE.md` 加上 `@AGENTS.md`，三家读同一份 |

<details>
<summary>会话操作详解</summary>

| 操作 | 做什么 |
| --- | --- |
| **继续这个会话** | 在原工作目录里启动 `claude --resume <id>`、`codex resume <id>`、`opencode --session <id>`、`gemini --resume <id>` 或 `agy --conversation <id>` |
| **转到 Codex 继续** | 在项目目录打开新的 Codex 会话。也可以从菜单选择其他目标客户端 |
| **同客户端开新会话** | 带着交接包在原客户端重新开始 |
| **上下文分析** | 见上文「上下文管理」 |
| **瘦身后继续** | 生成瘦身副本并在其中继续，原会话不动 |
| **只生成交接包** | 预览后按回车，把文件保存到 `~/.local/share/teri/packs/` |
| **改名 / 星标 / 备注** | 见上文「会话与项目」 |
| **子代理会话** | 有子代理时出现，只读查看 |
| **合并已选的会话** | 用空格选了两个以上会话时出现 |
| **导出** | 选择纯对话 Markdown、带工具记录的 Markdown、原始 JSONL（OpenCode 为可导入的 JSON）或交接包。导出前会遮盖可识别的密钥 |
| **复制 / 移动到其他项目** | 仅支持 Claude 和 Codex。复制会改写项目路径并分配新的会话 ID。移动还会归档并删除原会话 |
| **立即归档 / 从归档恢复** | gzip 归档，记录 SHA-256；恢复时校验，原位置已有文件就不覆盖。OpenCode 会话通过 `opencode session import` 恢复 |
| **删除** | 先完整归档，确认归档和原文件一致后才删除（OpenCode 用 `opencode session delete`）；之后仍可以恢复 |

</details>

**从 Claude Code 转到 Codex**

1. 在会话列表选中 `CL` 会话，按 `t` 预览交接包。反向交接时选 `CX` 会话。
2. 用 ↑ ↓ 核对目标、约束和下一步。按 `e` 可编辑，按 `Esc` 取消。
3. 按回车打开新会话。原会话保留，两边共享项目文件，各自记录后续消息。

只想保存文件时，按 `z` 预览，再按回车。详见[交接说明](docs/使用说明.md#交接会话)。

<p align="center">
  <img src="assets/teri-reader.png" alt="teri 全文阅读视图" width="100%">
</p>

底部一行显示当前视图可用的按键。操作结果以浮动通知显示：普通通知 4 秒、错误通知 8 秒后自动收起。按 `?` 打开帮助。也支持鼠标滚轮。

## 快捷键

方向键、<kbd>Enter</kbd> 和 <kbd>Esc</kbd> 就能完成所有操作，字母键只是快捷方式。

| 页面 | 按键 | 操作 |
| --- | --- | --- |
| 任意列表 | ↑ ↓ 或 j k | 上下移动选择；PgUp / PgDn、Home / End 翻页和跳到首尾 |
| 项目 | → 或 l | 进入该项目的会话列表 |
| 会话 | → 或 l | 打开全文 |
| 会话 / 全文 | ← 或 h | 回到上一层 |
| 项目 | Enter | 项目菜单：查看会话、新建会话、归档全部、自动归档开关、压缩策略、项目记忆、空间用量、移出名单 |
| 会话 | Enter | 会话操作菜单 |
| 菜单 | ↑ ↓ / Enter 或 → / Esc 或 ← | 选择 / 执行或进入子菜单 / 返回；数字键 1–9 直接跳到对应项 |
| 确认框 | ← → / Enter / Esc | 在「取消」和「确定」之间切换 / 执行 / 取消；默认停在「取消」 |
| 全文 | ← → | 跳到上一轮 / 下一轮提问 |
| 全文 | t 或 Tab | 显示或隐藏工具调用和输出，保持阅读位置 |
| 全文 | p | 钉住或取消钉住 ▸ 所指的消息；n / N 跳到下一条 / 上一条 |
| 全文 | f | 从 ▸ 所在的这一轮分叉出新会话 |
| 交接预览 | e | 用 `$VISUAL` 或 `$EDITOR` 修改交接包 |
| 交接预览 | ↑ ↓ / Enter / Esc | 滚动 / 确认交接或保存 / 取消 |
| 压缩策略 | ↑ ↓ / ← → / Enter | 选择 / 修改 / 保存 |
| 任意 | Esc | 关闭菜单、退出全文、清除搜索；在最外层退出 |

<details>
<summary>进阶快捷键</summary>

| 页面 | 按键 | 操作 |
| --- | --- | --- |
| 会话 | `/` | 搜索标题、会话 ID、客户端和模型，多个词同时匹配 |
| 会话 | b | 按占用从大到小排序，再按恢复最近更新顺序 |
| 会话 | c | 继续选中的会话 |
| 会话 | t | 预览交接包，按回车转到目标客户端继续 |
| 会话 | z | 预览后按回车，只生成交接包 |
| 会话 | i | 上下文分析 |
| 会话 | 空格 | 多选（用于合并交接） |
| 会话 | s | 加 / 取消星标 |
| 任意 | S | 全文搜索本项目所有会话 |
| 会话 | e | 导出 |
| 会话 | a | 立即归档 |
| 会话 | d 或 Delete | 删除（先归档） |
| 任意 | r 或 F5 | 重新扫描 |
| 任意 | Tab | 切换项目 / 会话面板 |
| 任意 | ? | 帮助 |
| 任意 | q 或 Ctrl+C | 退出 |

</details>

## CLI（脚本 / cron）

不带参数运行 `teri` 会加入当前目录并打开界面；带子命令时直接输出，不打开界面。

| 命令 | 作用 |
| --- | --- |
| `teri` | 把当前目录加入管理名单并打开界面 |
| `teri open` | 只打开界面，不加入当前目录 |
| `teri add [目录]` | 加入管理名单 |
| `teri rm [目录]` | 移出管理名单（不删除任何文件） |
| `teri ls` | 项目、会话数、待归档数和最近活动 |
| `teri sessions [目录] --sort size` | 按磁盘占用从大到小列出每条会话的原生、归档和合计大小，子会话单列 |
| `teri sessions [目录]` | 列出项目下的会话：归档状态、客户端、ID、消息数、更新时间、大小、标题 |
| `teri sessions --all` | 列出本机发现的会话，包括未关联项目的记录 |
| `teri archive [--all] [--quiet]` | 归档当前项目（或全部项目）里有新内容的会话；只追加的会话只压缩新增部分 |
| `teri ctx <会话ID>` | 上下文分析：用量、构成、最大的几条、能省下的、压缩记录 |
| `teri pack <ID>... [--to 目标]` | 生成交接包并打印路径。传入多个会话 ID 时合并为一个文件 |
| `teri handoff <ID> <目标>` | 按目标端最高保真单一路径交接（Codex/Claude/OpenCode 原生多轮转录，Antigravity/Gemini 单文件） |
| `teri slim <会话ID>` | 生成瘦身副本，打印新会话文件 |
| `teri fork <会话ID> [--turn N]` | 保留前 N 轮分叉（默认全部），打印继续新会话的命令 |
| `teri rename <会话ID> <新标题>` | 改名，写回客户端自己的标题记录 |
| `teri grep <关键词> [--all]` | 全文搜索 |
| `teri stats [目录] [--all] [--days N]` | 用量统计 |
| `teri prune --max-size 2G [--days N] [--all] [--yes]` | 按原生会话总大小预览清理，最旧优先，归档另计。项目菜单 →「空间用量」可查占用 |
| `teri prune --days N [--all] [--yes]` | 清理 N 天没动过的会话（先归档；不加 `--yes` 只预览） |
| `teri memory [--link]` | 项目记忆文件状态；`--link` 在 CLAUDE.md 加上 `@AGENTS.md` |
| `teri brief [--write]` | 提炼项目简报；`--write` 写进 AGENTS.md 的 teri 区块 |
| `teri statusline` | Claude 状态栏（从 stdin 读 Claude 给的 JSON） |
| `teri hook <事件> --client <c>` | 压缩钩子调用的入口（由 teri 自动安装，一般不用手动运行） |

```bash
teri ls
teri sessions ~/projects/web-app
teri ctx 3f2a91c0
teri pack 3f2a91c0
teri grep "connection refused"
teri stats --all --days 30
teri prune --days 90          # 先看会删哪些
teri prune --max-size 2G --days 30  # 以 2 GB 为目标，保护最近 30 天的会话
# 每小时归档一次
0 * * * * $HOME/.cargo/bin/teri archive --all --quiet
```

## 配置

| 位置 | 内容 |
| --- | --- |
| `~/.local/share/teri/projects.json` | 管理名单和自动归档开关（遵循 `XDG_DATA_HOME`） |
| `~/.local/share/teri/index-cache.json` | 会话元数据缓存，按文件大小和修改时间失效；删掉也无妨 |
| `~/.local/share/teri/archive/` | `{claude,codex,opencode}/<会话ID>.jsonl.gz` 与同名 `.json`（原路径、字节数、SHA-256、统计） |
| `~/.local/share/teri/packs/` | 交接包和压缩钩子的检查点。以前生成的文件仍保留在磁盘上 |
| `~/.local/share/teri/compact-prompt.md` | 统一压缩提示词，第一次用到时写入默认内容，可随意修改 |
| `~/.local/share/teri/pins.json` | 钉住的消息 |
| `~/.local/share/teri/marks.json` | 星标和备注 |
| `~/.local/share/teri/events.jsonl` | 压缩钩子的运行记录（时间、会话、触发方式、压缩前用量、检查点路径、错误） |
| `~/teri-exports/<项目>/` | 导出文件 |

Windows 下 `~` 对应 `%USERPROFILE%`（默认数据目录为 `%USERPROFILE%\.local\share\teri`）。

| 环境变量 | 作用 |
| --- | --- |
| `TERI_HOME` | 改变数据目录 |
| `TERI_EXPORT_DIR` | 改变导出目录 |
| `TERI_CLAUDE_BIN` / `TERI_CODEX_BIN` / `TERI_OPENCODE_BIN` | 指定启动的 `claude` / `codex` / `opencode` 程序 |
| `TERI_GEMINI_BIN` / `TERI_ANTIGRAVITY_BIN` | 指定启动的 `gemini` / `agy` 可执行文件 |
| `TERI_GEMINI_HOME` / `GEMINI_CLI_HOME` | 前者直接指定 `.gemini` 目录，优先于后者。后者指定它的上级目录，默认是用户主目录 |
| `TERI_ANTIGRAVITY_HOME` | 只扫描指定的 Antigravity CLI 数据目录，例如 `~/.gemini/antigravity-cli`。默认还会扫描 App 和 IDE |
| `TERI_OPENCODE_DB` | 指定 OpenCode 数据库，默认 `$XDG_DATA_HOME/opencode/opencode.db` |
| `CLAUDE_CONFIG_DIR` / `CODEX_HOME` | 与 Claude Code / Codex 自己的含义一致，teri 从这里读会话 |
| `TERI_SUMMARIZER` | 指定生成项目简报的客户端，可选 `claude` 或 `codex` |
| `TERI_CLAUDE_WINDOW` / `TERI_CODEX_WINDOW` / `TERI_OPENCODE_WINDOW` | 覆盖水位计算用的上下文窗口，如 `200k`、`1m`；默认 Codex 取它记录的值，其余按用量推断（超过 200k 视为 1M） |
| `TERI_PACK_PCT` | 交接时用于估算预算的目标窗口百分比，默认 15 |
| `TERI_STATUSLINE_WARN` | 状态栏提醒的阈值（百分比），默认 80 |

原文件变短或被改写时，旧归档会改名保留，不会被覆盖。原文件消失后，会话仍然显示，标为 ◌，可以查看、导出或恢复。

## 工作原理

teri 不运行常驻进程，也不使用异步运行时。启动时，后台线程列出 `~/.claude/projects/*/*.jsonl`（含 `subagents/`）、`~/.codex/sessions/**/rollout-*.jsonl(.zst)` 和 `~/.codex/archived_sessions/`。对缓存里没有、或大小和修改时间变了的文件，按行做轻量识别：先看行首的 `type` 字段，只解析消息和工具调用相关的行，跳过加密推理这类大块内容；多个文件并行处理。结果写入缓存，再与归档索引合并。OpenCode 的会话存在 SQLite 里，teri 只读打开数据库，用聚合查询取统计；归档时把一个会话导出成 JSONL，内容和 `opencode session export` 一致，恢复时交给 `opencode session import`。界面用 Ratatui 绘制，右下角预览在选中会话后由后台读取和排版，普通日志从末尾分块向前找最近 14 条消息。快速滚动时跳过中间项，最近 16 个预览可复用，重新扫描时清空缓存。

上下文分析和交接包使用相同的会话记录。teri 将各客户端的记录整理成提问、回复、思考、工具调用、工具输出、注入内容、压缩这几类，每条带估算的 token 数（中日韩字符按 1 个、其余按 4 字节 1 个估算），有实测用量时按实测值缩放。归档 Claude / Codex 这类只追加的日志时，先核对旧归档对应的前缀 SHA-256，一致就只把新增部分压成一个新的 gzip 段接在后面。

```mermaid
flowchart LR
    A[Claude Code<br/>~/.claude/projects] --> C[并行扫描<br/>大小 + mtime 缓存]
    B[Codex<br/>~/.codex/sessions] --> C
    O[OpenCode<br/>opencode.db 只读] --> C
    R[Gemini CLI / Antigravity<br/>只读记录] --> D
    C --> D[按 cwd 归到项目]
    E[归档索引<br/>archive/*.json] --> D
    D --> F[Ratatui 界面]
    F -->|继续 / 新会话| G[claude / codex / opencode / gemini / agy]
    F -->|交接| H[交接包]
    F -->|归档 / 恢复| E
```

<details>
<summary>项目结构</summary>

```text
assets/                        README 截图（虚构的演示会话）
docs/使用说明.md               日常用法
src/main.rs                    命令行入口与子命令
src/tui.rs                     界面：面板、菜单、全文阅读、后台任务
src/model.rs                   管理名单、会话扫描与缓存、归档与恢复
src/ops.rs                     读取、导出、交接、复制和移动、删除、启动命令
src/opencode.rs                OpenCode：只读 SQLite、导出 JSONL、import / delete
src/gemini.rs                  Gemini CLI 会话日志与项目匹配
src/antigravity.rs             Antigravity 会话索引与对话记录
src/context.rs                 统一事件流、上下文用量和构成、压缩记录、工作状态
src/pack.rs                    交接包、统一压缩提示词
src/pins.rs                    钉住的消息
src/policy.rs                  三家的压缩设置与钩子的读写（带备份）
src/hook.rs                    压缩钩子：快照、检查点、补回；Claude 状态栏
src/memory.rs                  生成项目简报、更新 AGENTS.md 简报区块和 CLAUDE.md 引用
src/marks.rs                   星标和备注
src/parse.rs                   各客户端记录 → 角色、类型、文本
src/util.rs                    时间、原子写、密钥遮盖、UUID
```

</details>

## 路线图

0.3.0 是第一个「上下文管理」版本，0.4.0 补齐了清单里的大部分。清单来自对 0.2 的代码审查和功能讨论，完成一项勾一项。

**修复**

- [x] Claude 的压缩摘要被当成「你」的提问计数和显示
- [x] 交接包没用上各家自己写的压缩摘要
- [x] 交接包丢掉了全部工具输出，包括报错
- [x] 交接包按字节而不是 token 估算，中文会话压得过狠
- [x] 生成交接包时界面卡顿（改为后台生成）
- [x] 会话变大后每次归档都重新压缩整个文件（改为增量归档）
- [x] 交接包内容经命令行参数传给 `claude` / `codex` / `opencode`，同机其他用户可以用 `ps` 看到（0.4：改用原生的 `--append-system-prompt-file` / 让模型自己读文件）
- [x] Claude 子代理会话、Codex 的 `.zst` 和归档会话、OpenCode 子会话没有纳入（0.4）

**看清上下文**

- [x] 上下文水位：列表里显示用量占窗口的比例
- [x] 压缩时间线：全文里显示每次原生压缩，列表显示次数
- [x] 上下文构成分析：按类型、按工具拆分，列出最大的几条
- [x] 浪费提示：反复读取的文件、超大工具输出
- [x] 项目级的 token 与费用统计（`teri stats`；费用只有 OpenCode 自己记录）

**交接包**

- [x] 采用最近可读的原生压缩摘要，补充后续对话
- [x] 预览估算的 token 数、摘录和截短的段数
- [x] 保留钉住的内容
- [x] 摘录报错和部分测试、评估结果
- [x] 按 token 计预算
- [x] 按目标产品的窗口设预算（默认 15%，`TERI_PACK_PCT`）
- [x] 交接前在 `$EDITOR` 里修改
- [ ] 交接前逐条勾选要带的内容

**对接各家的压缩**

- [x] 压缩策略面板：按项目或全局统一设置三家的自动压缩
- [x] 统一压缩提示词：Claude（经钩子）和 Codex（经配置）共用一份
- [x] 压缩前完整归档，并保存交接包作为检查点
- [x] 压缩后补回钉住的内容和工作状态
- [x] `teri statusline`：给 Claude 状态栏显示水位，超过阈值时提示交接
- [x] OpenCode 的压缩提示词和钩子（经原生插件的 `compaction` 钩子）

**会话手术**

- [x] 瘦身后继续（Claude、Codex）
- [ ] 瘦身支持 OpenCode（目前建议用它原生的 `compaction.keep` 和插件）
- [x] 从第 N 轮分叉出新会话（原生优先）
- [x] 多个会话合并成一个交接包

**项目记忆**

- [x] 项目简报：从最近的会话提炼约定、决定和坑，写进 AGENTS.md
- [x] CLAUDE.md 与 AGENTS.md 统一：用 Claude 原生的 `@AGENTS.md` 引用，三家读同一份
- [x] 全文搜索所有会话的正文
- [x] 星标和备注；改名写回各家自己的标题
- [ ] 标签

**命令行与维护**

- [x] `teri ctx`、`teri pack`、`teri slim`
- [x] `teri stats`、`teri fork`、`teri grep`、`teri rename`、`teri prune`、`teri brief`、`teri memory`
- [x] 清理：按天数清理旧会话（`teri prune`），Claude 的 `cleanupPeriodDays` 可在压缩策略面板里设
- [x] 按空间上限清理（`teri prune --max-size 2G`）
- [x] 增量归档

## 开发

```bash
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
```

## 许可证

[MIT](LICENSE)
