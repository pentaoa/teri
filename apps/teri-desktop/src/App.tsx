import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  ArrowDownWideNarrow,
  ArrowRightLeft,
  Clock,
  Copy,
  Download,
  Folder,
  FolderPlus,
  FolderSearch,
  Gauge,
  GitBranch,
  Moon,
  MoreHorizontal,
  PanelLeft,
  Pencil,
  Play,
  RefreshCw,
  Scissors,
  Search,
  SlidersHorizontal,
  Star,
  Sun,
  Terminal,
  Wrench,
  X,
} from "lucide-react";
import teriLogoSvg from "./assets/teri-logo.svg";
import { ClientLogo } from "./components/ClientLogo";
import { MarkdownView } from "./components/Markdown";
import {
  ContextModal,
  EnvironmentModal,
  GlobalSearchModal,
  HandoffModal,
  InputModal,
} from "./components/Modals";
import { api, EnvStatusDto, MsgDto, SessionDto, WorkspaceDto } from "./types";

type SortMode = "time" | "size";
type ThemeMode = "light" | "dark";

function readInitialTheme(): ThemeMode {
  const saved = localStorage.getItem("teri-theme");
  if (saved === "light" || saved === "dark") return saved;
  return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

/** Keep React rows one-to-one with selectable sessions even if an older
 * backend returns duplicate keys (for example repeated Codex snapshots). */
function uniqueSessionRows(rows: SessionDto[]): SessionDto[] {
  const seen = new Set<string>();
  return rows.filter((s) => {
    if (seen.has(s.key)) return false;
    seen.add(s.key);
    return true;
  });
}

function WorkspaceSkeleton() {
  return (
    <div className="h-screen w-screen flex overflow-hidden surface-stage">
      <aside className="w-[220px] shrink-0 surface-rail divider-r flex flex-col">
        <div className="h-14 px-3.5 divider-b flex items-center">
          <div className="h-5 w-16 rounded" style={{ background: "var(--skeleton)" }} />
        </div>
        <div className="p-2.5 space-y-2">
          {[1, 2, 3, 4].map((n) => (
            <div key={n} className="h-8 rounded-lg" style={{ background: "var(--skeleton)" }} />
          ))}
        </div>
      </aside>
      <section className="w-[336px] shrink-0 surface-list divider-r flex flex-col">
        <div className="h-14 px-3.5 divider-b flex items-center">
          <div className="h-5 w-24 rounded" style={{ background: "var(--skeleton)" }} />
        </div>
        <div className="p-2.5 space-y-2">
          {[1, 2, 3, 4, 5, 6].map((n) => (
            <div key={n} className="h-14 rounded-lg" style={{ background: "var(--skeleton)" }} />
          ))}
        </div>
      </section>
      <main className="flex-1 surface-stage flex flex-col">
        <div className="h-14 px-6 divider-b flex items-center">
          <div className="h-5 w-64 rounded" style={{ background: "var(--skeleton)" }} />
        </div>
        <div className="p-7 space-y-4 max-w-[740px]">
          <div className="h-16 w-4/5 ml-auto rounded-xl" style={{ background: "var(--skeleton)" }} />
          <div className="h-24 w-full rounded-xl" style={{ background: "var(--skeleton)" }} />
        </div>
      </main>
    </div>
  );
}

export default function App() {
  const [theme, setTheme] = useState<ThemeMode>(readInitialTheme);
  const [ws, setWs] = useState<WorkspaceDto | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [railOpen, setRailOpen] = useState(() => window.innerWidth >= 960);

  const initialParams = useMemo(() => new URLSearchParams(window.location.search), []);
  const [projIdx, setProjIdx] = useState(() => {
    const raw = Number(initialParams.get("project"));
    return Number.isFinite(raw) && raw >= 0 ? raw : 0;
  });
  const [selectedKey, setSelectedKey] = useState<string | null>(() =>
    initialParams.get("session")
  );
  const [sortMode, setSortMode] = useState<SortMode>(() =>
    initialParams.get("sort") === "size" ? "size" : "time"
  );
  const [filterText, setFilterText] = useState("");

  // Thread state
  const [msgs, setMsgs] = useState<MsgDto[]>([]);
  const [msgsLoading, setMsgsLoading] = useState(false);
  const [msgsErr, setMsgsErr] = useState<string | null>(null);
  const [fullMode, setFullMode] = useState(false);
  const [showTools, setShowTools] = useState(false);

  // Environment / Auto-kernel bootstrap state
  const [env, setEnv] = useState<EnvStatusDto | null>(null);
  const [envOpen, setEnvOpen] = useState(false);
  const [checkingEnv, setCheckingEnv] = useState(false);
  const [installingKernel, setInstallingKernel] = useState(false);
  const [discovering, setDiscovering] = useState(false);
  const [installErr, setInstallErr] = useState<string | null>(null);

  // Modals & transient menu
  const [menuOpen, setMenuOpen] = useState(false);
  const [ctxOpen, setCtxOpen] = useState(false);
  const [handoffTarget, setHandoffTarget] = useState<string | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [addProjOpen, setAddProjOpen] = useState(false);
  const [globalSearchOpen, setGlobalSearchOpen] = useState(false);
  const [toast, setToast] = useState<{ text: string; cmd?: string; isError?: boolean } | null>(
    null
  );

  const filterRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const threadEndRef = useRef<HTMLDivElement>(null);
  const toastTimer = useRef<number | null>(null);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("teri-theme", theme);
  }, [theme]);

  // Responsive sidebar auto-adapt on window resize
  useEffect(() => {
    const onResize = () => {
      if (window.innerWidth < 880) setRailOpen(false);
      else if (window.innerWidth >= 1040) setRailOpen(true);
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const showToast = useCallback((text: string, isError = false, cmd?: string) => {
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    setToast({ text, cmd, isError });
    toastTimer.current = window.setTimeout(() => setToast(null), cmd ? 6500 : 3400);
  }, []);

  const loadEnv = useCallback(async (checkRemote: boolean) => {
    setCheckingEnv(true);
    try {
      const status = await api.getEnvironmentStatus(checkRemote);
      setEnv(status);
    } catch {
      // Background check is non-fatal
    } finally {
      setCheckingEnv(false);
    }
  }, []);

  const refresh = useCallback(
    async (silent = false) => {
      if (!silent) setRefreshing(true);
      try {
        const data = await api.loadWorkspace();
        setWs(data);
        setProjIdx((prev) =>
          data.projects.length === 0 ? 0 : Math.min(prev, data.projects.length - 1)
        );
        if (data.auto_discovered > 0) {
          showToast(`已自动导入 ${data.auto_discovered} 个本机工作区`);
        }
      } catch (e) {
        showToast(`扫描会话失败：${String(e)}`, true);
      } finally {
        setRefreshing(false);
      }
    },
    [showToast]
  );

  useEffect(() => {
    void refresh().then(() => loadEnv(true));
  }, [refresh, loadEnv]);

  useEffect(() => {
    const params = new URLSearchParams();
    if (projIdx > 0) params.set("project", String(projIdx));
    if (selectedKey) params.set("session", selectedKey);
    if (sortMode !== "time") params.set("sort", sortMode);
    const qs = params.toString();
    const next = qs ? `?${qs}` : window.location.pathname;
    window.history.replaceState(null, "", next);
  }, [projIdx, selectedKey, sortMode]);

  const currentProject = ws?.projects[projIdx] ?? null;

  const visibleSessions = useMemo(() => {
    if (!ws || !currentProject) return [];
    const q = filterText.trim().toLowerCase();
    const list = ws.sessions.filter((s) => {
      if (s.project_index !== currentProject.index) return false;
      if (!q) return true;
      return (
        s.title.toLowerCase().includes(q) ||
        s.client_label.toLowerCase().includes(q) ||
        s.short_id.toLowerCase().includes(q) ||
        s.model.toLowerCase().includes(q)
      );
    });
    if (sortMode === "size") {
      const sorted = [...list].sort((a, b) => b.size_bytes - a.size_bytes || b.last_ts - a.last_ts);
      return uniqueSessionRows(sorted);
    }
    return uniqueSessionRows([...list].sort((a, b) => b.last_ts - a.last_ts));
  }, [ws, currentProject, filterText, sortMode]);

  const selectedSession: SessionDto | null = useMemo(() => {
    if (visibleSessions.length === 0) return null;
    if (selectedKey) {
      const found = visibleSessions.find((s) => s.key === selectedKey);
      if (found) return found;
    }
    return visibleSessions[0];
  }, [visibleSessions, selectedKey]);

  const selectedIndex = useMemo(() => {
    if (!selectedSession) return -1;
    return visibleSessions.findIndex((s) => s.key === selectedSession.key);
  }, [visibleSessions, selectedSession]);

  useEffect(() => {
    setFullMode(false);
    setShowTools(false);
    setMenuOpen(false);
  }, [selectedSession?.key]);

  useEffect(() => {
    if (selectedIndex < 0 || !listRef.current) return;
    const row = listRef.current.querySelector<HTMLElement>(`[data-idx="${selectedIndex}"]`);
    row?.scrollIntoView({ block: "nearest" });
  }, [selectedIndex]);

  useEffect(() => {
    if (!selectedSession) {
      setMsgs([]);
      setMsgsErr(null);
      return;
    }
    let alive = true;
    setMsgsLoading(true);
    setMsgsErr(null);
    const delay = fullMode ? 0 : 35;
    const timer = window.setTimeout(() => {
      const req = fullMode
        ? api.getReader(selectedSession.key, showTools)
        : api.getPreview(selectedSession.key, 16);
      req
        .then((res) => {
          if (!alive) return;
          setMsgs(res);
          setMsgsLoading(false);
          if (!fullMode) {
            requestAnimationFrame(() => {
              threadEndRef.current?.scrollIntoView({ block: "end" });
            });
          }
        })
        .catch((e) => {
          if (!alive) return;
          setMsgs([]);
          setMsgsErr(String(e));
          setMsgsLoading(false);
        });
    }, delay);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [selectedSession?.key, fullMode, showTools]);

  const installedTargets = useMemo(() => {
    const all = ws?.clients.filter((c) => c.installed) ?? [];
    return all.length > 0 ? all : ws?.clients ?? [];
  }, [ws]);

  const defaultHandoffTarget = useCallback(
    (s: SessionDto) => {
      const other = installedTargets.find((c) => c.key !== s.client);
      return other?.key ?? installedTargets[0]?.key ?? "codex";
    },
    [installedTargets]
  );

  const handleResume = useCallback(
    async (s: SessionDto) => {
      try {
        const cmd = await api.resumeSession(s.key);
        showToast(`已在新终端继续 ${s.client_label} 会话`, false, cmd);
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [showToast]
  );

  const handleSlim = useCallback(
    async (s: SessionDto) => {
      try {
        const res = await api.slimSession(s.key);
        showToast(`已创建瘦身副本，节省约 ${res.saved_label}`);
        setCtxOpen(false);
        await refresh(true);
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [refresh, showToast]
  );

  const handleToggleStar = useCallback(
    async (s: SessionDto) => {
      try {
        const starred = await api.toggleStar(s.key);
        setWs((prev) =>
          prev
            ? {
                ...prev,
                sessions: prev.sessions.map((item) =>
                  item.key === s.key ? { ...item, star: starred } : item
                ),
              }
            : prev
        );
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [showToast]
  );

  const handleArchive = useCallback(
    async (s: SessionDto) => {
      try {
        const changed = await api.archiveSession(s.key);
        showToast(changed ? "已归档当前会话" : "归档已是最新");
        await refresh(true);
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [refresh, showToast]
  );

  const handleInstallKernel = useCallback(async () => {
    setInstallingKernel(true);
    setInstallErr(null);
    try {
      const res = await api.installCliKernel();
      showToast(
        res.path_updated
          ? `已安装 teri v${res.version} 并自动配置 PATH`
          : `已安装 teri v${res.version}`
      );
      await loadEnv(false);
    } catch (e) {
      const msg = String(e);
      setInstallErr(msg);
      showToast(msg, true);
    } finally {
      setInstallingKernel(false);
    }
  }, [loadEnv, showToast]);

  const handleDiscoverProjects = useCallback(async () => {
    setDiscovering(true);
    try {
      const added = await api.discoverProjects();
      await refresh(true);
      await loadEnv(false);
      showToast(added > 0 ? `新增 ${added} 个本机工作区` : "所有本机项目均已在管理名单中");
    } catch (e) {
      showToast(String(e), true);
    } finally {
      setDiscovering(false);
    }
  }, [loadEnv, refresh, showToast]);

  const modalActive =
    ctxOpen || handoffTarget !== null || renameOpen || addProjOpen || globalSearchOpen || envOpen;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setGlobalSearchOpen(true);
        return;
      }
      if (modalActive) return;

      const el = e.target as HTMLElement | null;
      if (el?.tagName === "INPUT" || el?.tagName === "TEXTAREA") {
        if (e.key === "Escape") {
          setFilterText("");
          filterRef.current?.blur();
        }
        return;
      }

      if (e.key === "ArrowDown" || e.key === "j") {
        e.preventDefault();
        if (visibleSessions.length > 0) {
          const next = Math.min(visibleSessions.length - 1, Math.max(0, selectedIndex + 1));
          setSelectedKey(visibleSessions[next].key);
        }
      } else if (e.key === "ArrowUp" || e.key === "k") {
        e.preventDefault();
        if (visibleSessions.length > 0) {
          const prev = Math.max(0, selectedIndex - 1);
          setSelectedKey(visibleSessions[prev].key);
        }
      } else if (e.key === "/") {
        e.preventDefault();
        filterRef.current?.focus();
      } else if (e.key === "t" && selectedSession) {
        e.preventDefault();
        setHandoffTarget(defaultHandoffTarget(selectedSession));
      } else if (e.key === "i" && selectedSession) {
        e.preventDefault();
        setCtxOpen(true);
      } else if (e.key === "s" && selectedSession) {
        e.preventDefault();
        void handleToggleStar(selectedSession);
      } else if (e.key === "r") {
        e.preventDefault();
        void refresh();
      } else if (e.key === "Escape") {
        setMenuOpen(false);
        if (filterText) setFilterText("");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    modalActive,
    visibleSessions,
    selectedIndex,
    selectedSession,
    defaultHandoffTarget,
    handleToggleStar,
    refresh,
    filterText,
  ]);

  const jumpToSession = (key: string) => {
    if (!ws) return;
    const found = ws.sessions.find((s) => s.key === key);
    if (!found) return;
    const pIdx = ws.projects.findIndex((p) => p.index === found.project_index);
    if (pIdx >= 0) setProjIdx(pIdx);
    setFilterText("");
    setSelectedKey(found.key);
  };

  if (ws === null) {
    return <WorkspaceSkeleton />;
  }

  return (
    <div
      className="h-screen w-screen flex overflow-hidden surface-stage text-[var(--text-1)]"
      onClick={() => menuOpen && setMenuOpen(false)}
    >
      {/* 1. LEFT WORKSPACE RAIL (shared 56px top bar baseline) */}
      {railOpen && (
        <aside className="w-[220px] shrink-0 surface-rail divider-r flex flex-col min-h-0">
          <div
            data-tauri-drag-region="deep"
            className="h-14 pl-[88px] pr-2.5 divider-b flex items-center justify-between shrink-0"
          >
            <div className="flex items-center gap-1.5 min-w-0">
              <img
                src={teriLogoSvg}
                alt="teri"
                width={18}
                height={18}
                draggable={false}
                className="shrink-0 select-none"
              />
              <span className="font-semibold text-[14px] tracking-tight text-[var(--text-1)]">
                teri
              </span>
            </div>

            <div className="flex items-center gap-0.5">
              <button
                onClick={() => setGlobalSearchOpen(true)}
                title="全局搜索 (Ctrl+K)"
                aria-label="全局搜索"
                className="w-6 h-6 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
              >
                <Search className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => void refresh()}
                title="重新扫描 (R)"
                aria-label="重新扫描"
                className="w-6 h-6 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${refreshing ? "animate-spin" : ""}`} />
              </button>
              <button
                onClick={() => setAddProjOpen(true)}
                title="添加工作区目录"
                aria-label="添加工作区目录"
                className="w-6 h-6 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
              >
                <FolderPlus className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <div className="flex-1 overflow-y-auto p-2 space-y-0.5 min-h-0">
            {ws.projects.length === 0 ? (
              <div className="px-2 py-5 space-y-2.5 text-[12.5px] text-[var(--text-2)]">
                <p>导入工作区即可统一管理本机 AI 对话并跨端交接。</p>
                <button
                  onClick={() => void handleDiscoverProjects()}
                  className="w-full py-1.5 px-3 rounded-lg btn-primary text-[12.5px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                >
                  <FolderSearch className="w-3.5 h-3.5" />
                  发现本机项目
                </button>
              </div>
            ) : (
              ws.projects.map((p, i) => {
                const active = i === projIdx;
                return (
                  <button
                    key={p.path}
                    onClick={() => {
                      setProjIdx(i);
                      setSelectedKey(null);
                    }}
                    title={p.path}
                    className={`w-full flex items-center gap-2 px-2.5 py-2 rounded-lg text-left cursor-pointer ${
                      active
                        ? "row-selected text-[var(--text-1)]"
                        : "row-interactive text-[var(--text-2)]"
                    }`}
                  >
                    <Folder className="w-3.5 h-3.5 shrink-0 opacity-70" />
                    <span className="truncate flex-1 text-[13px] font-medium">{p.name}</span>
                    <span className="text-[11.5px] font-code text-[var(--text-3)] shrink-0">
                      {p.session_count}
                    </span>
                  </button>
                );
              })
            )}
          </div>

          {env?.needs_kernel_action && (
            <div className="px-2 pb-2">
              <button
                disabled={installingKernel}
                onClick={() => void handleInstallKernel()}
                className="w-full px-2.5 py-2 rounded-lg text-left text-[12px] font-medium flex items-center gap-2 cursor-pointer transition"
                style={{ background: "var(--accent-soft)", color: "var(--accent-text)" }}
              >
                <Download className="w-3.5 h-3.5 shrink-0" />
                <span className="truncate">
                  {installingKernel
                    ? "正在拉取内核…"
                    : env.cli_installed
                    ? `更新内核至 v${env.latest_version ?? env.core_version}`
                    : "拉取命令行内核"}
                </span>
              </button>
            </div>
          )}

          <div className="px-2.5 py-2 divider-t flex items-center justify-between shrink-0">
            <button
              onClick={() => {
                setEnvOpen(true);
                void loadEnv(true);
              }}
              className="flex items-center gap-2 px-2 py-1.5 rounded-md btn-quiet text-[12.5px] cursor-pointer"
            >
              <SlidersHorizontal className="w-3.5 h-3.5" />
              <span>环境与内核</span>
            </button>

            <button
              onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
              title={theme === "dark" ? "切换到亮色模式" : "切换到暗色模式"}
              aria-label="切换主题"
              className="w-7 h-7 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
            >
              {theme === "dark" ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
            </button>
          </div>
        </aside>
      )}

      {/* 2. MIDDLE SESSION LIST (exact 56px top bar baseline) */}
      <section className="w-[320px] lg:w-[356px] shrink-0 surface-list divider-r flex flex-col min-h-0">
        <div
          data-tauri-drag-region="deep"
          className={`h-14 ${railOpen ? "pl-3.5" : "pl-[88px]"} pr-3.5 divider-b flex items-center justify-between gap-2 shrink-0`}
        >
          <div className="flex items-center gap-1.5 min-w-0">
            <button
              onClick={() => setRailOpen((v) => !v)}
              title={railOpen ? "收起工作区栏" : "展开工作区栏"}
              aria-label="切换工作区栏"
              className="w-7 h-7 rounded-md flex items-center justify-center btn-quiet cursor-pointer shrink-0"
            >
              <PanelLeft className="w-3.5 h-3.5" />
            </button>
            <h1 className="text-[14px] font-semibold text-[var(--text-1)] truncate">
              {currentProject?.name ?? "会话"}
            </h1>
          </div>

          <div className="flex items-center gap-0.5 shrink-0">
            <button
              onClick={() => setSortMode("time")}
              title="按时间排序"
              className={`px-2 py-1 rounded-md text-[12px] flex items-center gap-1 cursor-pointer ${
                sortMode === "time" ? "row-selected text-[var(--text-1)]" : "btn-quiet"
              }`}
            >
              <Clock className="w-3 h-3" />
              最新
            </button>
            <button
              onClick={() => setSortMode("size")}
              title="按体积排序"
              className={`px-2 py-1 rounded-md text-[12px] flex items-center gap-1 cursor-pointer ${
                sortMode === "size" ? "row-selected text-[var(--text-1)]" : "btn-quiet"
              }`}
            >
              <ArrowDownWideNarrow className="w-3 h-3" />
              体积
            </button>
          </div>
        </div>

        {/* Single dedicated filter input */}
        <div className="px-2.5 pt-2.5 pb-1.5 shrink-0">
          <div className="flex items-center gap-2 px-2.5 py-1.5 rounded-lg surface-subtle">
            <Search className="w-3.5 h-3.5 text-[var(--text-3)] shrink-0" />
            <input
              ref={filterRef}
              value={filterText}
              onChange={(e) => setFilterText(e.target.value)}
              placeholder="筛选会话"
              className="flex-1 bg-transparent text-[12.5px] text-[var(--text-1)] outline-none placeholder:text-[var(--text-3)]"
            />
            {filterText ? (
              <button
                onClick={() => setFilterText("")}
                aria-label="清除筛选"
                className="text-[var(--text-3)] hover:text-[var(--text-1)] cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            ) : (
              <span className="text-[11px] font-code text-[var(--text-3)] opacity-60">/</span>
            )}
          </div>
        </div>

        <div ref={listRef} className="flex-1 overflow-y-auto px-2 pb-2 space-y-0.5 min-h-0">
          {visibleSessions.length === 0 ? (
            <div className="py-14 text-center text-[13px] text-[var(--text-3)]">
              当前工作区暂无匹配会话
            </div>
          ) : (
            visibleSessions.map((s, i) => {
              const active = selectedSession?.key === s.key;
              const highCtx = s.ctx_pct >= 80;
              return (
                <div
                  key={s.key}
                  data-idx={i}
                  onClick={() => setSelectedKey(s.key)}
                  className={`group rounded-lg px-2.5 py-2.5 cursor-pointer space-y-1.5 ${
                    active ? "row-selected" : "row-interactive"
                  }`}
                >
                  <div className="flex items-start gap-2.5">
                    <div className="pt-[2px]">
                      <ClientLogo client={s.client} size={16} title={s.client_label} />
                    </div>
                    <div className="flex-1 min-w-0 text-[13px] font-medium text-[var(--text-1)] leading-snug line-clamp-2">
                      {s.title}
                    </div>
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleToggleStar(s);
                      }}
                      title={s.star ? "取消收藏" : "收藏"}
                      className={`p-0.5 rounded transition cursor-pointer shrink-0 ${
                        s.star
                          ? "opacity-100"
                          : "opacity-0 group-hover:opacity-100 text-[var(--text-3)] hover:text-[var(--text-1)]"
                      }`}
                      style={s.star ? { color: "var(--warn-fg)" } : undefined}
                    >
                      <Star className={`w-3.5 h-3.5 ${s.star ? "fill-current" : ""}`} />
                    </button>
                  </div>

                  <div className="flex items-center justify-between gap-2 pl-[26px] text-[11.5px] text-[var(--text-3)]">
                    <div className="flex items-center gap-3">
                      <span className="whitespace-nowrap">{s.updated_label}</span>
                      <span className="font-code whitespace-nowrap">{s.size_label}</span>
                    </div>
                    {highCtx && (
                      <span
                        className="px-1.5 py-0.5 rounded text-[10.5px] font-code font-medium shrink-0"
                        style={{
                          background: s.ctx_pct >= 90 ? "var(--danger-bg)" : "var(--warn-bg)",
                          color: s.ctx_pct >= 90 ? "var(--danger-fg)" : "var(--warn-fg)",
                        }}
                        title="上下文接近上限"
                      >
                        {s.ctx_pct}%
                      </span>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </section>

      {/* 3. RIGHT CONVERSATION STAGE (exact 56px top bar baseline) */}
      <main className="flex-1 min-w-0 surface-stage flex flex-col min-h-0">
        {!selectedSession ? (
          <div className="flex-1 flex items-center justify-center text-[13.5px] text-[var(--text-3)]">
            选择一个会话以查看对话或跨端交接
          </div>
        ) : (
          <>
            <header
              data-tauri-drag-region="deep"
              className="h-14 px-6 divider-b flex items-center justify-between gap-4 shrink-0"
            >
              <div className="min-w-0 flex items-center gap-2.5">
                <ClientLogo
                  client={selectedSession.client}
                  size={18}
                  title={selectedSession.client_label}
                />
                <div className="min-w-0">
                  <h2
                    className="text-[14px] font-semibold text-[var(--text-1)] truncate leading-tight"
                    title={selectedSession.title}
                  >
                    {selectedSession.title}
                  </h2>
                  {(selectedSession.model || selectedSession.branch) && (
                    <div className="flex items-center gap-3 text-[11px] text-[var(--text-3)] font-code mt-0.5 leading-none">
                      {selectedSession.model && (
                        <span className="truncate">{selectedSession.model}</span>
                      )}
                      {selectedSession.branch && (
                        <span className="inline-flex items-center gap-1 shrink-0">
                          <GitBranch className="w-3 h-3" />
                          {selectedSession.branch}
                        </span>
                      )}
                    </div>
                  )}
                </div>
              </div>

              {/* Actions: One filled primary CTA (交接) + quiet secondary controls */}
              <div className="flex items-center gap-1.5 shrink-0 relative">
                {selectedSession.can_resume && (
                  <button
                    onClick={() => void handleResume(selectedSession)}
                    className="px-2.5 py-1.5 rounded-lg btn-quiet text-[12.5px] font-medium flex items-center gap-1.5 cursor-pointer"
                  >
                    <Play className="w-3.5 h-3.5" />
                    继续
                  </button>
                )}

                <button
                  onClick={() => setCtxOpen(true)}
                  title="查看上下文占用与构成"
                  className="px-2.5 py-1.5 rounded-lg btn-quiet text-[12.5px] font-medium flex items-center gap-1.5 cursor-pointer"
                >
                  <Gauge className="w-3.5 h-3.5" />
                  <span className={selectedSession.ctx_pct > 0 ? "font-code" : ""}>
                    {selectedSession.ctx_pct > 0 ? `${selectedSession.ctx_pct}%` : "上下文"}
                  </span>
                </button>

                <button
                  onClick={() => setHandoffTarget(defaultHandoffTarget(selectedSession))}
                  className="px-3.5 py-1.5 rounded-lg btn-primary text-[12.5px] font-medium flex items-center gap-1.5 cursor-pointer"
                >
                  <ArrowRightLeft className="w-3.5 h-3.5" />
                  交接
                </button>

                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    setMenuOpen((v) => !v);
                  }}
                  aria-label="更多操作"
                  className="w-8 h-8 rounded-lg flex items-center justify-center btn-quiet cursor-pointer"
                >
                  <MoreHorizontal className="w-4 h-4" />
                </button>

                {menuOpen && (
                  <div
                    onClick={(e) => e.stopPropagation()}
                    className="absolute right-0 top-10 z-30 w-44 rounded-xl surface-elev p-1 space-y-0.5"
                    style={{
                      boxShadow: "var(--shadow-modal)",
                      border: "1px solid var(--border-strong)",
                    }}
                  >
                    {selectedSession.has_transcript && (
                      <button
                        onClick={() => {
                          setMenuOpen(false);
                          setFullMode(true);
                          setShowTools((v) => !v);
                        }}
                        className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[var(--text-1)] row-interactive cursor-pointer"
                      >
                        <Wrench className="w-3.5 h-3.5 text-[var(--text-2)]" />
                        {showTools ? "隐藏工具记录" : "显示工具记录"}
                      </button>
                    )}

                    {!selectedSession.read_only && (
                      <>
                        <button
                          onClick={() => {
                            setMenuOpen(false);
                            void handleSlim(selectedSession);
                          }}
                          className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[var(--text-1)] row-interactive cursor-pointer"
                        >
                          <Scissors className="w-3.5 h-3.5 text-[var(--text-2)]" />
                          生成瘦身副本
                        </button>
                        <button
                          onClick={() => {
                            setMenuOpen(false);
                            setRenameOpen(true);
                          }}
                          className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[var(--text-1)] row-interactive cursor-pointer"
                        >
                          <Pencil className="w-3.5 h-3.5 text-[var(--text-2)]" />
                          重命名
                        </button>
                        <button
                          onClick={() => {
                            setMenuOpen(false);
                            void handleArchive(selectedSession);
                          }}
                          className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-[var(--text-1)] row-interactive cursor-pointer"
                        >
                          <Archive className="w-3.5 h-3.5 text-[var(--text-2)]" />
                          归档备份
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>
            </header>

            {/* Clean Conversation Thread */}
            <div className="flex-1 overflow-y-auto px-7 py-6 selectable">
              <div className="max-w-[780px] mx-auto space-y-6">
                {!fullMode &&
                  selectedSession.has_transcript &&
                  selectedSession.msgs > msgs.length &&
                  !msgsLoading && (
                    <div className="flex justify-center">
                      <button
                        onClick={() => setFullMode(true)}
                        className="px-3 py-1 rounded-full surface-subtle btn-quiet text-[12px] cursor-pointer"
                      >
                        展开全部 {selectedSession.msgs} 条消息
                      </button>
                    </div>
                  )}

                {msgsLoading ? (
                  <div className="space-y-4">
                    <div
                      className="h-14 w-2/3 ml-auto rounded-xl"
                      style={{ background: "var(--skeleton)" }}
                    />
                    <div
                      className="h-24 w-full rounded-xl"
                      style={{ background: "var(--skeleton)" }}
                    />
                  </div>
                ) : msgsErr ? (
                  <div className="py-12 text-center text-[13px] text-[var(--text-2)]">
                    {msgsErr}
                  </div>
                ) : msgs.length === 0 ? (
                  <div className="py-12 text-center text-[13px] text-[var(--text-3)]">
                    暂无可显示的对话记录
                  </div>
                ) : (
                  msgs.map((m, i) => {
                    const isUser = m.role === "user" && !m.is_handoff;
                    const isTool =
                      m.kind === "tool_call" ||
                      m.kind === "tool_result" ||
                      m.kind === "reasoning";

                    if (isTool) {
                      return (
                        <div key={i} className="rounded-lg surface-subtle px-3.5 py-2.5 space-y-1">
                          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-3)]">
                            <span className="inline-flex items-center gap-1.5 text-[var(--text-2)]">
                              <Terminal className="w-3 h-3" />
                              {m.role_label}
                            </span>
                            <span>{m.ts_label}</span>
                          </div>
                          <pre className="whitespace-pre-wrap break-words text-[12px] leading-relaxed text-[var(--text-2)] font-code max-h-56 overflow-y-auto">
                            {m.text}
                          </pre>
                        </div>
                      );
                    }

                    if (isUser) {
                      return (
                        <div key={i} className="flex justify-end">
                          <div
                            className="max-w-[82%] rounded-2xl rounded-tr-sm px-4 py-2.5 text-[13.5px] leading-[1.65] text-[var(--text-1)] whitespace-pre-wrap break-words"
                            style={{ background: "var(--user-bubble)" }}
                            title={m.ts_label || undefined}
                          >
                            {m.text}
                          </div>
                        </div>
                      );
                    }

                    return (
                      <div key={i} className="space-y-1.5">
                        <div className="flex items-center gap-2 text-[12px] text-[var(--text-3)]">
                          <ClientLogo client={selectedSession.client} size={14} />
                          <span className="font-medium text-[var(--text-2)]">{m.role_label}</span>
                          <span>{m.ts_label}</span>
                        </div>
                        <div className="pl-[22px]">
                          <MarkdownView text={m.text} />
                        </div>
                      </div>
                    );
                  })
                )}
                <div ref={threadEndRef} />
              </div>
            </div>
          </>
        )}
      </main>

      {/* Quiet Toast */}
      {toast && (
        <div
          className="fixed bottom-4 right-4 z-50 max-w-[440px] rounded-xl px-4 py-2.5 text-[13px] surface-elev"
          style={{
            boxShadow: "var(--shadow-modal)",
            border: "1px solid var(--border-strong)",
            color: toast.isError ? "var(--danger-fg)" : "var(--text-1)",
          }}
        >
          <div>{toast.text}</div>
          {toast.cmd && (
            <div className="mt-2 flex items-center gap-2 rounded-md surface-subtle px-2.5 py-1.5">
              <code className="truncate text-[11.5px] text-[var(--text-2)] font-code flex-1 selectable">
                {toast.cmd}
              </code>
              <button
                onClick={() => {
                  void navigator.clipboard.writeText(toast.cmd!);
                  showToast("已复制命令");
                }}
                aria-label="复制命令"
                className="shrink-0 p-1 rounded btn-quiet cursor-pointer"
              >
                <Copy className="w-3.5 h-3.5" />
              </button>
            </div>
          )}
        </div>
      )}

      {/* Single-layer Modals */}
      {ctxOpen && selectedSession && (
        <ContextModal
          session={selectedSession}
          onSlim={() => void handleSlim(selectedSession)}
          onClose={() => setCtxOpen(false)}
        />
      )}

      {handoffTarget && selectedSession && (
        <HandoffModal
          session={selectedSession}
          targets={installedTargets}
          initialTarget={handoffTarget}
          onExecuted={(msg, cmd) => {
            showToast(msg, false, cmd);
            void refresh(true);
          }}
          onClose={() => setHandoffTarget(null)}
        />
      )}

      {envOpen && (
        <EnvironmentModal
          env={env}
          checking={checkingEnv}
          installing={installingKernel}
          discovering={discovering}
          installErr={installErr}
          onCheckRemote={() => void loadEnv(true)}
          onInstallKernel={() => void handleInstallKernel()}
          onDiscoverProjects={() => void handleDiscoverProjects()}
          onClose={() => setEnvOpen(false)}
        />
      )}

      {renameOpen && selectedSession && (
        <InputModal
          title="重命名会话"
          label="标题"
          placeholder="输入会话标题"
          initialValue={selectedSession.title}
          submitLabel="重命名"
          onSubmit={async (newTitle) => {
            await api.renameSession(selectedSession.key, newTitle);
            showToast("已重命名会话");
            await refresh(true);
          }}
          onClose={() => setRenameOpen(false)}
        />
      )}

      {addProjOpen && (
        <InputModal
          title="添加工作区目录"
          label="目录路径"
          placeholder="例如 C:\Users\name\project"
          submitLabel="添加目录"
          onSubmit={async (dir) => {
            await api.addProject(dir);
            showToast("已添加工作区");
            await refresh();
          }}
          onClose={() => setAddProjOpen(false)}
        />
      )}

      {globalSearchOpen && (
        <GlobalSearchModal
          onSelectSession={jumpToSession}
          onClose={() => setGlobalSearchOpen(false)}
        />
      )}
    </div>
  );
}
