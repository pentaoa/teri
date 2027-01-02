# teri user guide

`teri` manages local sessions for Claude Code, Codex, OpenCode, Gemini CLI and Antigravity on **Linux**, **macOS** and **Windows**. The interface is in Simplified Chinese. Use the arrow keys to browse, Enter to choose an action and Esc to go back.

## Adding a project

Type `teri` in a project directory. teri adds the directory to its list and opens on that project's sessions.

- **Subdirectories:** running `teri` inside a listed directory does not add the subdirectory. It opens the listed project instead.
- **Which project a session belongs to:** the deepest listed directory that contains the session's working directory (`cwd`). A session started in `~/projects/web-app/server` belongs to `web-app`.
- **Opening without adding:** use `teri open`.
- **Removing a project:** press Enter on it and choose 移出管理名单 (remove from list), or run `teri rm [dir]`. The project just stops being shown; session files and archives stay as they are.

## Browsing

The screen has four panels:

1. The **Projects** panel shows names, session counts and archive state. ● means up to date, ◐ means new content and – means all sessions are read-only.
2. **Activity:** messages per day for the selected project.
3. The **Sessions** panel lists the newest sessions first. `CL` is Claude Code, `CX` is Codex, `OC` is OpenCode, `GM` is Gemini CLI and `AG` is Antigravity. The rightmost column shows archive state.
   - ● archived
   - ◐ new content not yet archived
   - ○ never archived
   - ◌ the original file is gone; only the archive is left
   - – read-only, skipped by archiving and cleanup
4. **Preview:** model, branch, tool-call count and the last few turns of the selected session.

Press → on a project to open its sessions, and → on a session to open the reader. ← goes back.

### Gemini CLI and Antigravity

- For **Gemini CLI**, teri reads `session-*.jsonl` and older `session-*.json` files in `~/.gemini/tmp/<project>/chats/`. When both exist for one session, it uses JSONL.
- For **Antigravity**, teri scans the [documented data directories](https://antigravity.google/docs/hooks/) under `~/.gemini/`, named `antigravity-cli`, `antigravity` and `antigravity-ide`. The index supplies the workspace and title. Messages come from `transcript.jsonl` or `transcript_full.jsonl` in `brain/<id>/.system_generated/logs/`. An index-only session shows metadata and cannot be read, exported or handed off.
- **Read-only access** You can read, search, export Markdown and build handoff packs from available transcripts. teri skips these sessions during archiving and cleanup. Restore, delete, rename, copy, move, fork, slim and raw export are unavailable. Use the original client for changes.
- **Missing a session?** Run `teri sessions --all` to include records without a linked project. Use `teri pack <id>` to save a pack when a transcript exists.

### Inspect storage and clean up by hand

The storage column (占用) adds the native data and the current compressed archive. The bottom of the preview shows both sizes. A dash means the copy is absent. OpenCode stores messages in a shared database, so ≈ marks an estimate based on message and part bytes.

1. Press `b` in the list for largest first, then press it again for newest first. You can also open the sorted list from Storage usage in the project menu.
2. Review the preview and press `d`. The confirmation defaults to Cancel. Confirming updates and verifies the archive before removing the native session. The archive stays, so the disk space freed can be smaller than the total shown.
3. Press `r` to refresh. Each child session has a separate size in its parent's menu. Run `teri sessions --sort size` for a flat ranking that includes children.

Sizes use file lengths and exclude historical archive copies, indexes, handoff packs and exports.

## Reading

- ↑ ↓ scroll one line; PgUp / PgDn scroll a page; Home / End jump to the start or end.
- ← → jump to the previous or next prompt. The bottom-right corner shows which turn you are on.
- Press `n` / `N` to jump to the next / previous message. Press `p` to pin the message marked ▸ for the handoff pack. Compaction hooks also use your pins.
- A native compaction shows as a magenta divider (trigger and tokens before) followed by "⟳ compaction summary".
- `t` or Tab shows or hides tool calls, tool output and reasoning summaries, and keeps your place.
- Enter opens the session's action menu; Esc goes back to the list.

## Resuming a session

Press `c` on a session or press Enter and choose 继续这个会话 (resume). teri runs `claude --resume <id>`, `codex resume <id>`, `opencode --session <id>`, [`gemini --resume <id>`](https://geminicli.com/docs/cli/cli-reference/) or [`agy --conversation <id>`](https://antigravity.google/docs/cli/conversations/) in the original working directory. When you exit, teri refreshes the list. For Antigravity, teri can resume CLI sessions only. Resume App and IDE sessions in the original application.

A session whose original file is gone (◌) has to be restored from the archive before you can resume it.

## Handing off a session

### From Claude Code to Codex (GPT)

1. Run `teri` in the project and select a `CL` session in the session list. If you are in the reader, press `Esc` to return to the list.
2. Press `t` to preview the handoff pack, or press Enter and choose 转到 Codex 继续 (Continue in Codex). Scroll with ↑ ↓ to check the goal, constraints and progress. Press `e` to edit or `Esc` to cancel.
3. Press Enter. teri opens a new Codex session in the project directory and asks it to recap progress and next steps, then wait for your confirmation.

To go from Codex to Claude, select a `CX` session and press `t`, then Enter. To choose another client or start a fresh session in the same client, press Enter to open the session menu.

**Continue in Gemini or Antigravity** Install `gemini` or `agy` to see 转到 Gemini 继续 or 转到 Antigravity 继续 in the session menu. Select the target, review the preview and press Enter. teri saves `handoff.md` in a private directory for this transfer. It adds only that directory with [`--include-directories`](https://geminicli.com/docs/cli/cli-reference/) (Gemini) or [`--add-dir`](https://antigravity.google/docs/cli/reference/) (Antigravity), then asks the client to read the file via `--prompt-interactive`. teri never auto-approves permission requests.

**Save the handoff pack only** Press `z` in the session list to preview the pack, then Enter to save it without starting a client. You can also run `teri pack <id>` to save the file and print its path. Packs go in `~/.local/share/teri/packs/` by default. Previously generated files stay on disk.

### Check the contents

- teri assembles pins, the latest readable native summary and subsequent conversation excerpts locally. It condenses tool calls and includes selected errors, evaluation results and user corrections. Long messages may keep only the beginning and end. Attachments, live tool state, hidden reasoning and permissions stay with the original client.
- For a single session, the preview and `teri pack <id>` report included, total and shortened user and assistant text segments. The counts exclude summaries, extra excerpts and pins. The default budget is about 30,000 tokens. When a target is selected, teri budgets 15% of its window (adjustable with `TERI_PACK_PCT`), bounded between 4,000 and 30,000 tokens. Pins can push the pack over this estimate.
- In the reader, press `p` to pin key details such as dataset splits or metrics. Each pin holds up to 8,000 bytes. Press `e` in the preview to add longer results or the path to an artifact.

### Original session and title

The original session stays intact. Both clients share project files and keep independent histories. When transferring to Claude or Codex, teri tries to reuse the saved title. Other targets choose their own titles. Rename read-only sessions in the original client.

When transferring to **Codex, Claude Code or OpenCode**, teri automatically converts the selected dialogue directly into a **native multi-turn session** (native `rollout-*.jsonl` registered via `codex app-server` for Codex, native `parentUuid`-chained JSONL for Claude Code, and `opencode --standalone session import` for OpenCode), leaving zero leftover `.md` files on disk and opening directly into native multi-turn chat. Manual `$EDITOR` edits in the preview still take precedence via the edited pack file. For **Antigravity and Gemini CLI**, teri writes a single high-fidelity `handoff.md` inside a private directory (scaled to their 1M window up to 150k tokens) and automatically prunes stale transfer directories older than 7 days.

## Context analysis

Press `i` on a session (or pick "Context analysis" in the menu):

- Current context use and window. For sessions already compacted, only content after the last compaction counts.
- Make-up: tool output, tool calls, thinking, replies, your prompts, injected instructions, compaction summaries.
- Tool output split by tool, and the largest items.
- Possible savings: files read several times, huge tool outputs.

`teri ctx <session-id>` prints the same, plus the compaction history.

## Slim and continue

For when the context is weighed down by old tool output or inline audio/image blobs: teri streams the session into a new copy in which tool outputs over 1.5k tokens and inline audio/image binary blocks (including items retained inside Codex `compacted` snapshots) become one-line notes while prompts, short stdout and encrypted summaries stay intact, registers Codex clones with the local `codex app-server`, and resumes natively. The original is untouched. Claude and Codex only, for now.

## Compaction policy and hooks

Project menu → "Compaction policy…". The first row picks the scope: this project or global.

| Row | Written to |
| --- | --- |
| Claude auto-compaction / trigger | `autoCompactEnabled`, `env.CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` |
| Claude compaction hooks | `PreCompact`, `SessionStart(compact)` |
| Codex trigger | `model_auto_compact_token_limit` |
| Codex shared prompt | `experimental_compact_prompt_file`, pointing at teri's prompt file |
| Codex compaction hooks | `PreCompact`, `SessionStart(compact)` in `hooks.json`; approve them once with `/hooks` in Codex |
| OpenCode auto-compaction / trigger | `compaction.auto`, `compaction.buffer` |
| OpenCode compaction plugin | `.opencode/plugins/teri.js`: archives and checkpoints in the native `compaction` hook, and hands the shared prompt, pins and working state to the summarizer |
| Claude status line | `statusLine` runs `teri statusline` |
| Claude transcript retention | `cleanupPeriodDays` |

Project scope writes `.claude/settings.local.json`, `.codex/config.toml`, `.codex/hooks.json` and `opencode.json`; global scope writes each client's user config. Before each write teri copies the file to `<name>.teri-bak-<time>`. It changes only the keys it manages and keeps your other settings and your own hooks. teri leaves OpenCode `.jsonc` files alone.

With hooks enabled, teri archives the session and saves a handoff pack as a checkpoint before native compaction. Claude also receives the shared compaction prompt and pinned content. After compaction, the Claude and Codex hooks restore pins and any available goal, to-dos and changed file names.

Each run is logged in `~/.local/share/teri/events.jsonl`. A failing hook never blocks compaction.

The last row, "Edit the shared compaction prompt", opens `~/.local/share/teri/compact-prompt.md` in `$EDITOR`.

## Forking, merging and editing

- **Fork** In Claude, Codex or OpenCode sessions, move to a turn in the reader and press `f`. The new session keeps the history through that turn. The original stays intact. You can also run `teri fork <id> --turn N`.
- **Merge** Mark at least two sessions with Space, press Enter and choose Merge. teri uses the same excerpt rules for each conversation and splits the budget across them. Save the pack or open a new session. Run `teri pack <id> <id>...` to save the combined file directly.
- **Edit** Press `e` in the handoff preview to open `$VISUAL` or `$EDITOR`. Save and exit. teri masks recognizable secrets and refreshes the preview. Review it and press Enter to confirm. Removing the original title from the source line stops teri from setting the title. If the file is empty, missing or changed again, press `e` to review it again.

## Subagent sessions

Claude subagents (`<session>/subagents/`), Codex sub-threads and auto-review (guardian) sessions, and OpenCode child sessions hang under their parent: ⑂n after the title counts them, and "Subagent sessions" in the menu opens each one read-only. `teri sessions` lists them indented under the parent.

Codex compresses older sessions to `.jsonl.zst` and keeps sessions archived with `codex archive` in `~/.codex/archived_sessions/`; teri reads both. Resuming a session Codex archived runs `codex unarchive` first.

## Search, rename, stars and notes

- `S`: search the conversation, tool calls and output of every session in the project; Enter jumps to the message. CLI: `teri grep <words>` (`--all` for every project).
- Rename: "Rename…" in the menu writes each client's own title (Claude's `custom-title` record, as `/rename` does; Codex's `session_index.jsonl`; OpenCode's `session.update`), so the client's own list shows it too. CLI: `teri rename <id> <title>`.
- Star: `s`. Filter the list with `/` and `★` to see starred sessions.
- Note: "Note…" in the menu; shown above the preview. Stars and notes live only in teri's `marks.json`.

## Status line

Set "Claude status line" to teri in the compaction policy panel and Claude Code shows `▰▰▰▱▱▱▱▱ 42% 84k/200k ⟳2` at the bottom: the share is measured against Claude's own auto-compaction point, ⟳ counts compactions so far, and past 80% (`TERI_STATUSLINE_WARN`) it suggests handing off or pinning what must survive. An existing status line is replaced, with a backup.

## Project memory

Project menu → "Project memory…":

- Shows `AGENTS.md` (read natively by Codex and OpenCode) and `CLAUDE.md` (read natively by Claude Code), and whether Claude can see AGENTS.md.
- "Generate a project brief": your own claude / codex distills what the project is, conventions, common commands, key decisions and pitfalls from the last 10 sessions. You see a preview first; on confirmation it goes into a `<!-- teri:brief -->` block in `AGENTS.md`. Nothing outside the block changes, and the file is backed up first.
- "Make CLAUDE.md import AGENTS.md": adds `@AGENTS.md` (Claude's native import) to `CLAUDE.md`, so all three read the same file.

CLI: `teri memory [--link]`, `teri brief [--write]`.

## Usage and cleanup

- `teri stats [dir] [--all] [--days N]`: per client, sessions (subagents included), messages, input / cached / output tokens, the cost OpenCode records, the last 14 days and the most expensive sessions. Tokens come from each client's own records; Claude and Codex don't record cost and teri doesn't estimate it.
- `teri prune --days N [--all]`: lists sessions untouched for N days; with `--yes` each is archived in full, checked, then deleted from its original place. You can still restore it from teri.
- Open Storage usage in the project menu to see native usage per client, the total and the size of current archives. Counts include child sessions regardless of list filters. Storage usage includes read-only sessions. Cleanup excludes them from the size limit and never removes them.
- `teri prune --max-size 2G` previews the oldest sessions needed to bring the project's native usage down to 2 GB. With `--all`, all managed projects share one budget. Sizes use positive integers and powers of 1024, such as `512M` or `2G`.
- `teri prune --max-size 2G --days 30` protects the last 30 days. Undated sessions are also protected, so the target may be unreachable. Review the list and add `--yes` for a single cleanup run.
- Archives use additional disk space. OpenCode usage estimates message and part data in bytes. The SQLite file may retain its size. Removal is skipped if verification fails, the source changes or an OpenCode session still has children.
- Claude deletes old transcripts after 30 days by default. "Claude transcript retention" in the policy panel sets `cleanupPeriodDays`.

## Export

Session menu → 导出… (export):

- **Markdown, conversation only:** for reading and sharing.
- **Markdown with tool calls and output:** tool output is folded into `<details>` blocks.
- **Raw format** Claude and Codex export JSONL. OpenCode exports importable JSON. teri masks recognizable secrets before export.
- **Handoff pack** Export the excerpts as Markdown for another model or a colleague.

Exports go to `~/teri-exports/<project>/` (change it with `TERI_EXPORT_DIR`). When an export finishes, teri shows its path, its size and how many likely secrets it masked.

## Copying and moving to another project

Claude and Codex support copying and moving sessions across projects. Use these actions when renaming a directory or splitting a project.

- **Copy to another project:** rewrites the paths that belong to the original project so they point at the target project, and gives the copy a new session id. The original stays as it is, and both can be resumed.
- **Move to another project:** copies, then archives and deletes the original.

Only whole path segments are rewritten, so `/a/p` never touches `/a/p2`. If the session's working directory is a subdirectory of the original project, it maps to the same subdirectory in the target project.

## Archive, restore and delete

- **Automatic archiving** On startup, teri archives changed Claude, Codex and OpenCode sessions in listed projects. You can turn this off in the project menu.
- **Manual archiving:** 立即归档 (archive now) in the session menu, or press `a`; or 归档全部会话 (archive all) in the project menu.
- **Scheduled archiving:** put `teri archive --all --quiet` in cron.
- **Restore:** for a session whose file is gone (◌), choose 从归档恢复 (restore). teri writes it back to its original path after checking its SHA-256, and never overwrites an existing file.
- **Delete:** 删除 in the session menu, or press `d`. teri archives the session first and deletes it only after checking that the archive matches the file. It will not delete a session that is still being written. The confirm dialog selects Cancel by default.

Archives live in `~/.local/share/teri/archive/{claude,codex,opencode}/`. Each session has a `.jsonl.gz` file and a matching `.json` file with its original path, byte count, SHA-256, archive time and stats. If an original file gets shorter or is rewritten, teri renames the older archive with a timestamp and keeps it.

## New sessions

Press Enter on a project and choose the 新建 (new session) entry for the client you want. teri starts the client in the project directory. Installing `gemini` or `agy` adds a New Gemini session or New Antigravity session entry.

## Search

Press `/` in the session list and type. teri searches titles, session ids, client names (`claude` / `codex` / `opencode` / `gemini` / `antigravity` or `agy`) and model names. Separate words with spaces; all of them must match. Press Enter or ↓ to finish typing, or Esc to clear the search.

## Command line

```
teri                    add the current directory and open the UI
teri open               open the UI only
teri add [dir]          add a directory to the list
teri rm [dir]           remove a directory from the list
teri ls                 projects, session counts, sessions to archive, last activity
teri sessions [dir]     list sessions
teri sessions --all     list all discovered sessions, including those without a linked project
teri archive [--all]    archive sessions with new content (--quiet prints nothing)
teri ctx <session-id>   context analysis and compaction history (an id prefix is enough)
teri pack <id>... [--to target] save a handoff pack and print its path, merging multiple sessions into one file
teri handoff <id> <target>      hand off via the target's single highest-fidelity path (native multi-turn or single file)
teri slim <session-id>  make a slimmed copy and print the new session file
teri fork <session-id> [--turn N]   fork
teri rename <session-id> <title>    rename
teri grep <words>       full-text search
teri stats              usage stats
teri prune --days N     clean up old sessions (--yes to act)
teri prune --max-size 2G  preview cleanup by total native size
teri memory / brief     project memory
teri statusline         Claude status line
teri --version
```

## FAQ

**The session list is empty.** Make sure the sessions' working directories are inside a listed directory. Check from the command line with `teri sessions <dir>`.

**teri starts the wrong executable.** Set its path with `TERI_CLAUDE_BIN`, `TERI_CODEX_BIN`, `TERI_OPENCODE_BIN`, `TERI_GEMINI_BIN` or `TERI_ANTIGRAVITY_BIN`.

**My Claude Code, Codex or OpenCode data is not in the default place.** teri reads `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `XDG_DATA_HOME`, the same as those tools. You can also point at the OpenCode database directly with `TERI_OPENCODE_DB`.

**Gemini or Antigravity records are elsewhere.** Point `TERI_GEMINI_HOME` directly at `.gemini`. Otherwise teri looks for `.gemini` under `GEMINI_CLI_HOME` or your home directory. Setting `TERI_ANTIGRAVITY_HOME` limits Antigravity scanning to the specified CLI data directory, e.g. `~/.gemini/antigravity-cli`. The `TERI_*_HOME` overrides affect discovery only.

**I want teri's data somewhere else.** Set `TERI_HOME`.

**The gauge uses the wrong window.** Claude and OpenCode do not record the window size, so teri infers it from usage (over 200k means 1M). Set it with e.g. `TERI_CLAUDE_WINDOW=200k`.

**Does building a handoff pack call a model?** Generating a pack uses local records only. The receiving client gets the pack when you confirm a handoff. Generating a project brief separately uses model quota. Set `TERI_SUMMARIZER` to `claude` or `codex` to choose the client for briefs.

**Why is the Codex compaction summary empty?** Some server-side compactions store encrypted data only. teri starts from the latest readable summary. If none is available, it selects excerpts from the full conversation within the budget.
