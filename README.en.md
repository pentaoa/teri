<h1 align="center">teri</h1>

<p align="center">
  <a href="README.md">简体中文</a> &nbsp; / &nbsp; <strong>English</strong>
</p>

<p align="center">
  <strong>Local sessions for Claude Code, Codex, OpenCode, Gemini CLI and Antigravity</strong>
</p>

<p align="center">
  <code>teri</code> groups local sessions by project in a btop-style terminal UI. Browse with the arrow keys and press Enter to resume, hand off or export a session. Archived sessions remain recoverable if the original files disappear.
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
  <a href="#quick-start"><strong>Get started</strong></a> &nbsp; / &nbsp;
  <a href="docs/usage.en.md">User guide</a> &nbsp; / &nbsp;
  <a href="#what-it-shows">Features</a> &nbsp; / &nbsp;
  <a href="#keys">Keys</a>
</p>

<br>

<p align="center">
  <img src="assets/teri-hero.png" alt="teri: projects, sessions, activity chart and session preview" width="100%">
</p>

<p align="center">
  <sub>The screenshots show made-up demo sessions. The interface is in Simplified Chinese.</sub>
</p>

---

> [!IMPORTANT]
> **Data and permissions** Archiving, search and handoff pack generation run locally. When you confirm a handoff, the receiving client gets the content you previewed. Project briefs use your configured model client. teri archives and verifies a session before removing its native copy.

## Quick start

Use Linux or macOS (x86_64, ARM64) or Windows (x86_64) with [Claude Code](https://docs.anthropic.com/en/docs/claude-code), [Codex CLI](https://github.com/openai/codex), [OpenCode](https://opencode.ai), [Gemini CLI](https://geminicli.com/docs/cli/cli-reference/) or [Antigravity CLI](https://antigravity.google/docs/cli/conversations/). See the [user guide](docs/usage.en.md) for daily use.

**Install a binary**  Download the matching archive and `SHA256SUMS` from [GitHub Releases](https://github.com/pentaoa/teri/releases/latest). Choose `unknown-linux-musl` (`.tar.gz`) for Linux, `apple-darwin` (`.tar.gz`) for macOS, or `x86_64-pc-windows-msvc` (`.zip`) for Windows. Use `aarch64` for Apple silicon or other ARM64 systems and `x86_64` for Intel or AMD. Verify the SHA-256 checksum, extract the archive, place `teri` (`teri.exe` on Windows) on your PATH and run `teri --version`. On Windows, teri automatically discovers `.cmd` CLI shims and the `codex.exe` bundled inside Codex Desktop.

**Build from source**  Install stable Rust and a C compiler.

```bash
git clone https://github.com/pentaoa/teri.git
cd teri
cargo install --path . --locked
```

Go to any project directory and type `teri`. teri adds the directory to its list, opens the UI and selects that project. A directory already on the list, or one inside a listed directory, is not added again. Each session goes to the deepest listed directory that contains its working directory.

On the first run, teri scans local sessions in the background and archives Claude Code, Codex and OpenCode sessions in listed projects. Later runs archive only changed sessions.

Run `teri --version` to see the installed version.

> [!NOTE]
> When you resume a session or start a new one, teri hands the terminal over to the selected client. When that program exits, teri comes back to the same view and rescans. Press <kbd>q</kbd>, or <kbd>Esc</kbd> at the top level, to quit. Nothing keeps running afterwards.

### Gemini CLI and Antigravity

- Select a Gemini CLI (`GM`) or Antigravity CLI (`AG`) session and press `c` to run `gemini --resume <id>` or `agy --conversation <id>`. Antigravity App and IDE transcripts also carry the `AG` badge. Resume those sessions in their original app.
- Install `gemini` or `agy` to make Gemini or Antigravity available in the session menu. Press Enter to choose a target. Once you confirm the preview, teri adds only a private directory containing this handoff pack to the target workspace. The client's permission settings still apply.
- teri treats these records as read-only. You can search, export Markdown and hand off sessions with readable transcripts. Archiving and cleanup skip them. Rename, fork, copy, move, slim and raw export are unavailable.
- Run `teri sessions --all` to find sessions without a linked project. Use `teri pack <id>` to save a handoff pack when a transcript is available. See [what teri reads](docs/usage.en.md#gemini-cli-and-antigravity).

## What it shows

| View | Content |
| --- | --- |
| **Projects** | Listed directories, session counts and archive state (● up to date / ◐ new content / – read-only sessions only) |
| **Activity** | A btop-style bar chart of messages per day for the selected project. Its width follows the window |
| **Sessions** | `CL` / `CX` / `OC` / `GM` / `AG` badge, title, message count, context gauge (`▰▰▰▱▱ 72%`; ⟳n means the client compacted it n times), last update, storage (native data plus current archive) and archive state. Claude titles come from the custom title, then the AI title, then the first prompt; Codex titles come from the thread name |
| **Preview** | Model, branch, tool-call count, current context use, compaction count and the last few turns. The bottom border shows native size, archive size and total usage |
| **Reader** | The whole conversation. Jump turn by turn and show or hide tool calls and their output. Native compactions show as a divider plus the summary. Press <kbd>p</kbd> to pin a message |
| **Action menu** | Press Enter to resume, analyze context, hand off, slim, export, copy, move, archive, restore or delete a session |

<p align="center">
  <img src="assets/teri-menu.png" alt="teri session action menu" width="100%">
</p>

## Context management

Press `t` to hand off a session or `z` to save the handoff pack alone. Both open a preview first. The project menu lets you configure automatic compaction for Claude Code, Codex and OpenCode.

| Feature | What it does |
| --- | --- |
| **Context gauge** | Reads the token usage each client records (Claude's `usage`, Codex's `token_count`, OpenCode's `tokens`) and shows it as a share of the window |
| **Context analysis** | Press <kbd>i</kbd>: what the live context is made of (tool output, tool calls, thinking, images & attachments, injected instructions…), including items retained inside Codex `compacted` snapshots, split by tool, with the largest items and savings hints (repeated file reads, huge outputs, retained inline media blobs) |
| **Compaction timeline** | Recognises each client's native compaction record (Claude `compact_boundary`, Codex `compacted`, OpenCode `compaction`) and shows the pre-compaction token count and the summary in the reader |
| **Handoff pack** | Includes pins, the latest readable native summary and dialogue turns; consecutive tool calls fold into compact one-line summaries while real dialogue is packed first. The preview shows estimated tokens and included/clipped segment counts |
| **Pins** | Press <kbd>p</kbd> in the reader to include the current message in the handoff pack. Compaction hooks also use your pins |
| **Slim and continue** | Streams the session into a new copy in which tool outputs over 1.5k tokens and inline audio/image binary blobs (including items retained inside Codex `compacted` snapshots) become one-line notes while prompts, short stdout and encrypted summaries stay intact, registers it in the desktop index and resumes natively. The original is untouched (Claude, Codex) |
| **Compaction policy** | Open "Compaction policy…" in the project menu to set automatic compaction and its trigger point per project or globally. teri backs up the configuration before writing |
| **Shared compaction prompt** | The Claude and OpenCode compaction hooks and Codex’s `experimental_compact_prompt_file` can share `~/.local/share/teri/compact-prompt.md` |
| **Compaction hooks** | Install `PreCompact` and `SessionStart(compact)`. Before compaction, teri archives the session and saves a handoff pack as a checkpoint. Afterwards it restores pins, to-dos and changed file names |
| **OpenCode compaction plugin** | Installs `.opencode/plugins/teri.js`, which uses OpenCode's native `compaction` hook: archive and checkpoint first, then hand the shared prompt, pins and working state to OpenCode's summarizer |
| **Claude status line** | `teri statusline` plugs into Claude's native `statusLine`: context gauge, compaction count, and a nudge near the compaction point (`TERI_STATUSLINE_WARN`, default 80%) |
| **Handoff budget** | About 30,000 tokens by default. Scales to 15% of the target client's real window (`TERI_PACK_PCT` configurable): up to 45k for Codex and 150k for 1M-window targets (Antigravity, Gemini) |
| **Edit before handoff** | Press <kbd>e</kbd> in the preview. Save and exit the editor, check the changes and press Enter to confirm |
| **Fork from any turn** | Press <kbd>f</kbd> in the reader to fork a new session that keeps everything up to that turn. OpenCode uses its own `session.fork`; at the last turn Claude uses `--fork-session` and Codex `codex fork`; mid-way, teri writes a truncated copy |
| **Merge sessions** | Mark sessions with Space, press Enter and choose Merge. teri uses the same excerpt rules for each conversation and splits the budget across them |
| **Cross-client handoff** | The original stays intact and each direction takes one highest-fidelity path automatically: Codex, Claude Code and OpenCode receive native multi-turn sessions (zero `.md` files left on disk, resume directly into chat); Antigravity and Gemini receive one high-fidelity private `handoff.md` with automatic cleanup of stale transfer folders older than 7 days |

<details>
<summary>Compaction settings across clients</summary>

| Setting | Claude Code | Codex | OpenCode |
| --- | --- | --- | --- |
| This project | `.claude/settings.local.json` | `.codex/config.toml`, `.codex/hooks.json` (trusted projects only) | `opencode.json` |
| Global | `~/.claude/settings.json` | `~/.codex/config.toml`, `~/.codex/hooks.json` | `~/.config/opencode/opencode.json` |
| Auto-compaction switch | `autoCompactEnabled` | — | `compaction.auto` |
| Trigger point | `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` (under `env`) | `model_auto_compact_token_limit` | `compaction.buffer` |
| Compaction prompt | `PreCompact` hook output | `experimental_compact_prompt_file` | Added to the summarizer's system prompt by the plugin's `compaction` hook |
| Compaction hooks | `PreCompact`, `SessionStart` | `PreCompact`, `SessionStart` (approve once with `/hooks` in Codex) | `.opencode/plugins/teri.js` (global: `~/.config/opencode/plugins/`) |
| Transcript retention | `cleanupPeriodDays` (deleted after 30 days by default) | — | — |
| Status line | `statusLine` → `teri statusline` | Codex has its own | — |

</details>

### Case study: recovering multi-GB multimodal sessions

In long multimodal Codex sessions with frequent screenshots, artwork or audio clips, each server-side `compacted` record writes its retained `replacement_history` (paired 1:1 with `replacement_history_metadata`) onto a single JSONL line—inline base64 `input_audio` and `input_image` blocks included. Over dozens of compactions, the rollout file grows past multiple gigabytes while the final active `compacted` snapshot alone can still carry tens of megabytes of binary blobs. Once the thread nears the context limit again, pre-turn remote compaction must re-upload nearly 100 MB over WebSocket on every turn and gets trapped in 300-second stream timeouts.

<p align="center">
  <img src="assets/case-slim.en.png" alt="teri multimodal multi-GB session slimming and compaction recovery" width="100%">
</p>

Measured locally on two multi-day multimodal Codex sessions:

- **Diagnose (`teri ctx`)** Skips superseded historical snapshots and inspects only the final active `compacted` snapshot plus subsequent turns: in the 2.26 GB Session A (41 compactions, 3,675 tool calls), it pinpointed a single 98.7 MB active snapshot carrying 173 inline audio/image blocks; in the 1.31 GB Session B (31 compactions), it identified 38.7 MB of active inline media alongside 73k tokens of script output noise.
- **Stream-slim (`teri slim`)** Streams a new session line by line (leaving the original untouched), strips inline audio/image blobs and tool outputs over 1.5k tokens while preserving all prompts, short stdout, encrypted compaction summaries and 1:1 `replacement_history_metadata` alignment, and registers the new thread with the local `codex app-server`. Session A's active snapshot dropped from **98.7 MB to 1.2 MB (-98.8%)** in 4.0 seconds; Session B dropped from **1.31 GB to 137 MB (-89.8%)** in 2.7 seconds with zero inline binary bloat left.
- **Native compaction or local handoff** With upload payloads back to normal size, native Codex compaction succeeded in a single pass with zero retries—dropping Session A from **245k / 258k (94%) to 37k (14%)** and Session B from **151k / 258k (58%) to 40k (15%)**. When starting fresh or switching clients is preferable, `teri pack` distills the same multi-GB logs locally in ~2.8 seconds into a **~29k-token** handoff pack.

### Multi-dimensional cross-agent handoff evaluation

Evaluated on a real 5-day Codex session (154.7 MB, 897 dialogue turns, 5,923 tool calls, 37 encrypted compactions) and an 8.7 MB multi-turn Antigravity session, comparing `v1.3.0` (raw tool-call lines + 30k cap) against `v1.4.0` (tool-burst folding, dialogue-first packing, 1M window scaling and native multi-turn conversion):

<p align="center">
  <img src="assets/eval-handoff.en.png" alt="teri multi-dimensional cross-agent handoff evaluation" width="100%">
</p>

- **Zero multi-day blackout (Codex → Antigravity)**: Under `v1.3.0`, 5,923 tool lines starved the 30k budget and blacked out 3 full days (0/666 messages retained; 8.1% overall). In `v1.4.0`, `teri` builds a single 416 KB high-fidelity file in **0.93 s** retaining **897/897 (100.0%, 0 clipped)**, infers the active working repository and passes live Day-1 & Day-5 model recall.
- **Zero-MD native multi-turn conversion (Codex, Claude Code, OpenCode)**: `Antigravity → Codex` (2.36 s, 9 native turns / 18 UI items, 6.4 s direct recall with zero file reads), `Codex → OpenCode` (2.84 s, 46 native turns / 92 messages imported natively), `Antigravity → Claude Code` (0.14 s, 9 turns with `parentUuid` chain) and `Codex → Codex` (3.17 s, 56 turns / 112 items, **-99.7%** smaller) all land directly as native multi-turn sessions with zero leftover Markdown files.

## Sessions and projects

| Feature | What it does |
| --- | --- |
| **Subagent sessions** | Claude `subagents/`, Codex sub-threads and auto-review (guardian) sessions, and OpenCode child sessions hang under their parent (⑂n in the list, browsable from the menu) instead of cluttering the list |
| **Compressed and archived Codex sessions** | Reads the `.jsonl.zst` files Codex compresses and sessions archived with `codex archive`; resuming runs `codex unarchive` first |
| **Full-text search** | Press <kbd>S</kbd> to search the conversation, tool calls and output of every session in the project; Enter jumps to the message. CLI: `teri grep` |
| **Rename** | Writes each client's own title: Claude's `custom-title` record (what `/rename` writes), Codex's `session_index.jsonl`, OpenCode's `session.update` |
| **Stars and notes** | <kbd>s</kbd> stars a session; notes come from the menu. Both live in teri only. Filter the list by `★` to see starred sessions |
| **Usage stats** | `teri stats`: sessions, messages, input / cached / output tokens per client (subagents included), the cost OpenCode records, the last 14 days, and the most expensive sessions |
| **Cleanup** | `teri prune --days N`: sessions untouched for N days are archived in full, checked, then deleted from their original place. Preview by default |
| **Project memory** | Project menu → "Project memory…": your own claude / codex distills a project brief from recent sessions; after a preview it goes into a teri block in `AGENTS.md` (read natively by Codex and OpenCode). One more step adds `@AGENTS.md` to `CLAUDE.md`, so all three read the same file |

<details>
<summary>Session actions in detail</summary>

| Action | What it does |
| --- | --- |
| **Resume this session** | Start `claude --resume <id>`, `codex resume <id>`, `opencode --session <id>`, `gemini --resume <id>` or `agy --conversation <id>` in the session's original working directory |
| **Continue in Codex** | Open a new Codex session in the project directory. You can also choose another target from the menu |
| **Start a new session in the same client** | Start over with the handoff pack in the original client |
| **Context analysis** | See "Context management" above |
| **Slim and continue** | Makes a slimmed copy and resumes it; the original is untouched |
| **Save handoff pack only** | Review the preview and press Enter to save the file in `~/.local/share/teri/packs/` |
| **Rename / star / note** | See "Sessions and projects" above |
| **Subagent sessions** | Shown when the session has any; read-only |
| **Merge the marked sessions** | Shown when two or more sessions are marked with Space |
| **Export** | Markdown (conversation only), Markdown (with tool calls and output), raw JSONL (for OpenCode, JSON that `opencode session import` accepts), or the handoff pack. Secrets are masked first |
| **Copy / move to another project** | Available for Claude and Codex. Copying rewrites project paths and assigns a new session ID. Moving also archives and deletes the original |
| **Archive now / restore from archive** | gzip archive with a SHA-256 record. Restore checks the hash and never overwrites a file that is already there. OpenCode sessions are restored with `opencode session import` |
| **Delete** | Archives first and deletes only after checking the archive matches the file (OpenCode uses `opencode session delete`). You can still restore it later |

</details>

**From Claude Code to Codex**

1. Select a `CL` session in the session list and press `t` to preview the handoff pack. For the reverse direction, select a `CX` session.
2. Scroll with ↑ ↓ and check the goal, constraints and next steps. Press `e` to edit or `Esc` to cancel.
3. Press Enter to start a new session. The original stays intact. Both sessions share project files and keep independent histories.

To save the file alone, press `z` to preview it, then Enter. See the [handoff guide](docs/usage.en.md#handing-off-a-session).

<p align="center">
  <img src="assets/teri-reader.png" alt="teri reader view" width="100%">
</p>

The bottom line lists the keys for the current view. Results appear as floating notices that close after 4 seconds, or after 8 seconds for errors. Press `?` for help. The mouse wheel also scrolls.

## Keys

The arrow keys, <kbd>Enter</kbd> and <kbd>Esc</kbd> are enough for everything. Letter keys are shortcuts.

| Where | Key | Action |
| --- | --- | --- |
| Any list | ↑ ↓ or j k | Move the selection. PgUp / PgDn page through the list; Home / End jump to the first or last item |
| Projects | → or l | Open the project's sessions |
| Sessions | → or l | Open the reader |
| Sessions / reader | ← or h | Go back one level |
| Projects | Enter | Project menu: sessions, new session, archive all, auto-archive on or off, compaction policy, project memory, storage usage, remove from list |
| Sessions | Enter | Session action menu |
| Menu | ↑ ↓ / Enter or → / Esc or ← | Choose / run or open a submenu / go back. Keys 1–9 jump to that item |
| Confirm dialog | ← → / Enter / Esc | Switch between Cancel and the action / run it / cancel. Cancel is selected by default |
| Reader | ← → | Previous / next prompt |
| Reader | t or Tab | Show or hide tool calls and output without losing your place |
| Reader | p | Pin or unpin the message marked ▸; n / N jump to the next / previous message |
| Reader | f | Fork a new session from the turn marked ▸ |
| Handoff preview | e | Edit the pack in `$VISUAL` or `$EDITOR` |
| Handoff preview | ↑ ↓ / Enter / Esc | Scroll / confirm handoff or save / cancel |
| Compaction policy | ↑ ↓ / ← → / Enter | Choose / change / save |
| Anywhere | Esc | Close a menu, leave the reader, clear the search; quits at the top level |

<details>
<summary>More shortcuts</summary>

| Where | Key | Action |
| --- | --- | --- |
| Sessions | `/` | Search titles, session ids, client and model; all words must match |
| Sessions | b | Sort largest first. Press again to return to newest first. |
| Sessions | c | Resume the selected session |
| Sessions | t | Preview a handoff pack and press Enter to continue in the receiving client |
| Sessions | z | Preview a handoff pack and press Enter to save the file alone |
| Sessions | i | Context analysis |
| Sessions | Space | Mark (for a merged handoff) |
| Sessions | s | Star / unstar |
| Anywhere | S | Full-text search across the project's sessions |
| Sessions | e | Export |
| Sessions | a | Archive now |
| Sessions | d or Delete | Delete (archives first) |
| Anywhere | r or F5 | Rescan |
| Anywhere | Tab | Switch between the project and session panels |
| Anywhere | ? | Help |
| Anywhere | q or Ctrl+C | Quit |

</details>

## CLI (scripts / cron)

`teri` with no arguments adds the current directory and opens the UI. With a subcommand, teri prints the result and exits without opening the UI.

| Command | What it does |
| --- | --- |
| `teri` | Add the current directory to the list and open the UI |
| `teri open` | Open the UI without adding the current directory |
| `teri add [dir]` | Add a directory to the list |
| `teri rm [dir]` | Remove a directory from the list. No files are deleted |
| `teri ls` | Projects, session counts, sessions waiting to be archived, and last activity |
| `teri sessions [dir] --sort size` | List native, archived and total storage for each session, largest first, including separate rows for child sessions |
| `teri sessions [dir]` | List a project's sessions: archive state, client, id, messages, last update, size, title |
| `teri sessions --all` | List all discovered sessions, including those without a linked project |
| `teri archive [--all] [--quiet]` | Archive sessions with new content in the current project, or in all projects. For append-only logs only the new part is compressed |
| `teri ctx <session-id>` | Context analysis: usage, make-up, largest items, possible savings, compaction history |
| `teri pack <id>... [--to target]` | Save a handoff pack and print its path. Pass multiple session IDs to combine them in one file |
| `teri handoff <id> <target>` | Hand off via the target's single highest-fidelity path (native multi-turn for Codex/Claude/OpenCode; single file for Antigravity/Gemini) |
| `teri slim <session-id>` | Make a slimmed copy and print the new session file |
| `teri fork <session-id> [--turn N]` | Fork keeping the first N turns (default: all) and print the command that opens it |
| `teri rename <session-id> <title>` | Rename, written to the client's own title record |
| `teri grep <words> [--all]` | Full-text search |
| `teri stats [dir] [--all] [--days N]` | Usage stats |
| `teri prune --max-size 2G [--days N] [--all] [--yes]` | Preview oldest-first cleanup by total native session size. Archives are separate. See Storage usage in the project menu. |
| `teri prune --days N [--all] [--yes]` | Clean up sessions untouched for N days (archived first; preview without `--yes`) |
| `teri memory [--link]` | Project memory files; `--link` adds `@AGENTS.md` to CLAUDE.md |
| `teri brief [--write]` | Distill a project brief; `--write` puts it in AGENTS.md's teri block |
| `teri statusline` | Claude status line (reads Claude's JSON on stdin) |
| `teri hook <event> --client <c>` | Entry point for the compaction hooks (teri installs these; you rarely run it by hand) |

```bash
teri ls
teri sessions ~/projects/web-app
teri ctx 3f2a91c0
teri pack 3f2a91c0
teri grep "connection refused"
teri stats --all --days 30
teri prune --days 90          # see what would go first
teri prune --max-size 2G --days 30  # target 2 GB and keep the last 30 days
# archive every hour
0 * * * * $HOME/.cargo/bin/teri archive --all --quiet
```

## Configuration

| Location | Content |
| --- | --- |
| `~/.local/share/teri/projects.json` | The project list and the auto-archive switch (follows `XDG_DATA_HOME`) |
| `~/.local/share/teri/index-cache.json` | Session metadata cache, invalidated by file size and modification time. Safe to delete |
| `~/.local/share/teri/archive/` | `{claude,codex,opencode}/<session-id>.jsonl.gz` with a matching `.json` (original path, byte count, SHA-256, stats) |
| `~/.local/share/teri/packs/` | Handoff packs and checkpoints from compaction hooks. Previously generated files stay on disk |
| `~/.local/share/teri/compact-prompt.md` | The shared compaction prompt. Written with defaults on first use; edit it freely |
| `~/.local/share/teri/pins.json` | Pinned messages |
| `~/.local/share/teri/marks.json` | Stars and notes |
| `~/.local/share/teri/events.jsonl` | Compaction hook log (time, session, trigger, context before, checkpoint path, errors) |
| `~/teri-exports/<project>/` | Exports |

On Windows, `~` maps to `%USERPROFILE%` (default data directory: `%USERPROFILE%\.local\share\teri`).

| Environment variable | Effect |
| --- | --- |
| `TERI_HOME` | Use a different data directory |
| `TERI_EXPORT_DIR` | Use a different export directory |
| `TERI_CLAUDE_BIN` / `TERI_CODEX_BIN` / `TERI_OPENCODE_BIN` | The `claude` / `codex` / `opencode` program to launch |
| `TERI_GEMINI_BIN` / `TERI_ANTIGRAVITY_BIN` | Path to the `gemini` / `agy` executable |
| `TERI_GEMINI_HOME` / `GEMINI_CLI_HOME` | The first points directly to `.gemini` and takes precedence. The second points to its parent, which defaults to your home directory |
| `TERI_ANTIGRAVITY_HOME` | Scan only this Antigravity CLI data directory, e.g. `~/.gemini/antigravity-cli`. By default teri also scans the App and IDE |
| `TERI_OPENCODE_DB` | The OpenCode database; defaults to `$XDG_DATA_HOME/opencode/opencode.db` |
| `CLAUDE_CONFIG_DIR` / `CODEX_HOME` | Same meaning as in Claude Code and Codex; teri reads sessions from there |
| `TERI_SUMMARIZER` | Select `claude` or `codex` to generate project briefs |
| `TERI_CLAUDE_WINDOW` / `TERI_CODEX_WINDOW` / `TERI_OPENCODE_WINDOW` | Override the context window used by the gauge, e.g. `200k`, `1m`. By default Codex uses the value it records; for the others teri infers it from usage (over 200k means 1M) |
| `TERI_PACK_PCT` | Percentage of the target window used to estimate the handoff budget, default 15 |
| `TERI_STATUSLINE_WARN` | Status line warning threshold in percent, default 80 |

If an original file gets shorter or is rewritten, teri renames the older archive and keeps it. If an original file disappears, its session is still listed, marked ◌, and you can read, export or restore it.

## How it works

teri has no daemon and no async runtime. At startup, a background thread lists `~/.claude/projects/*/*.jsonl` (including `subagents/`) and `~/.codex/sessions/**/rollout-*.jsonl(.zst)` and `~/.codex/archived_sessions/`. Files missing from the cache, or whose size or modification time changed, are read line by line. teri first checks the line's `type` field, so it parses only message and tool-call lines and skips large items such as encrypted reasoning. Several files are processed in parallel. The results go into the cache and are merged with the archive index. OpenCode keeps sessions in SQLite: teri opens the database read-only and gets the stats with aggregate queries. To archive a session it exports it as JSONL whose content matches `opencode session export`, and restoring hands it to `opencode session import`. Ratatui draws the UI. The preview loads and wraps text in the background, skipping intermediate selections during fast scrolling. For plain logs it reads backwards in blocks until it finds 14 messages. It caches up to 16 previews until the next scan.

```mermaid
flowchart LR
    A[Claude Code<br/>~/.claude/projects] --> C[Parallel scan<br/>size + mtime cache]
    B[Codex<br/>~/.codex/sessions] --> C
    O[OpenCode<br/>opencode.db read-only] --> C
    R[Gemini CLI / Antigravity<br/>read-only records] --> D
    C --> D[Group by cwd into projects]
    E[Archive index<br/>archive/*.json] --> D
    D --> F[Ratatui UI]
    F -->|resume / new session| G[claude / codex / opencode / gemini / agy]
    F -->|hand off| H[Handoff pack]
    F -->|archive / restore| E
```

Context analysis and handoff packs use the same session records. teri groups each client's records into prompts, replies, thinking, tool calls, tool output, injected content and compactions, each with an estimated token count (one per CJK character, one per 4 bytes otherwise), scaled to the measured usage when there is one. When archiving append-only logs (Claude, Codex), teri checks the SHA-256 of the prefix the old archive covers; if it matches, only the new part is compressed and appended as another gzip member.

<details>
<summary>Project layout</summary>

```text
assets/                        README screenshots (made-up demo sessions)
docs/usage.en.md               Day-to-day usage
src/main.rs                    Command-line entry and subcommands
src/tui.rs                     UI: panels, menus, reader, background jobs
src/model.rs                   Project list, session scan and cache, archive and restore
src/ops.rs                     Reading, export, handoff packs, copy and move, delete, launch commands
src/opencode.rs                OpenCode: read-only SQLite, JSONL export, import / delete
src/gemini.rs                  Gemini CLI session logs and project matching
src/antigravity.rs             Antigravity session index and transcripts
src/context.rs                 Unified event stream, context usage and breakdown, compaction history and working state
src/pack.rs                    Handoff packs and the shared compaction prompt
src/pins.rs                    Pinned messages
src/policy.rs                  Reading and writing each client's compaction settings and hooks (with backups)
src/hook.rs                    Compaction hooks: snapshot, checkpoint, re-inject; Claude status line
src/memory.rs                  Project brief generation, AGENTS.md updates and the CLAUDE.md import
src/marks.rs                   Stars and notes
src/parse.rs                   Client records → role, kind, text
src/util.rs                    Time, atomic writes, secret masking, UUIDs
```

</details>

## Roadmap

0.3.0 was the first "context management" release; 0.4.0 finishes most of the list. The list comes from a code review of 0.2 and a feature discussion; items are ticked as they land.

**Fixes**

- [x] Claude's compaction summary was counted and shown as one of your prompts
- [x] Packs ignored the summaries the clients wrote themselves
- [x] Packs dropped all tool output, errors included
- [x] Packs were budgeted in bytes, not tokens, so Chinese sessions were cut too hard
- [x] The UI froze while a pack was built (now built in the background)
- [x] Every archive run re-compressed the whole file (now incremental)
- [x] Pack text reached `claude` / `codex` / `opencode` as a command-line argument, so other users on the machine could see it with `ps` (0.4: native `--append-system-prompt-file`, or the model reads the file)
- [x] Claude subagent sessions, Codex `.zst` and archived sessions, and OpenCode child sessions were not read (0.4)

**See the context**

- [x] Context gauge: usage as a share of the window, in the list
- [x] Compaction timeline: each native compaction in the reader, the count in the list
- [x] Context make-up: by kind and by tool, plus the largest items
- [x] Waste hints: files read again and again, huge tool outputs
- [x] Per-project token and cost stats (`teri stats`; only OpenCode records cost)

**Handoff packs**

- [x] Include the latest readable native summary and excerpts from subsequent turns
- [x] Preview token estimates and counts of included and shortened segments
- [x] Include pinned content
- [x] Excerpt errors and selected test or evaluation results
- [x] Token-based budgets
- [x] Budget for the receiving product's window (default 15%, `TERI_PACK_PCT`)
- [x] Edit the pack in `$EDITOR` before handing off
- [ ] Pick which items to carry over

**Working with each client's compaction**

- [x] Compaction policy panel: auto-compaction for all three, per project or global
- [x] One compaction prompt shared by Claude (via the hook) and Codex (via config)
- [x] Archive the session and save a handoff pack as a checkpoint before compaction
- [x] Put pins and working state back after compaction
- [x] `teri statusline`: context gauge for the Claude status line, with a handoff hint past a threshold
- [x] OpenCode compaction prompt and hooks (through the native plugin `compaction` hook)

**Session surgery**

- [x] Slim and continue (Claude, Codex)
- [ ] Slimming for OpenCode (for now, use its native `compaction.keep` and the plugin)
- [x] Fork a new session from turn N (native first)
- [x] Merge several sessions into one pack

**Project memory**

- [x] Project brief distilled from recent sessions (conventions, decisions, pitfalls), written into AGENTS.md
- [x] One memory file for all three: CLAUDE.md imports AGENTS.md with Claude's native `@AGENTS.md`
- [x] Full-text search across every session
- [x] Stars and notes; renames go to each client's own title
- [ ] Tags

**CLI and upkeep**

- [x] `teri ctx`, `teri pack`, `teri slim`
- [x] `teri stats`, `teri fork`, `teri grep`, `teri rename`, `teri prune`, `teri brief`, `teri memory`
- [x] Cleanup by age (`teri prune`); Claude's `cleanupPeriodDays` is in the policy panel
- [x] Cleanup by size cap (`teri prune --max-size 2G`)
- [x] Incremental archives

## Development

```bash
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
```

## License

[MIT](LICENSE)
