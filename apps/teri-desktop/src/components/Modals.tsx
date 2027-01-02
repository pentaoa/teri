import React, { useEffect, useRef, useState } from "react";
import {
  Check,
  Download,
  FolderSearch,
  Loader2,
  RefreshCw,
  Scissors,
  Search,
  X,
} from "lucide-react";
import {
  api,
  ClientInfo,
  ContextAnalysisDto,
  EnvStatusDto,
  HandoffPreviewDto,
  SearchHitDto,
  SessionDto,
} from "../types";
import { ClientLogo } from "./ClientLogo";

export function ContextModal({
  session,
  onSlim,
  onClose,
}: {
  session: SessionDto;
  onSlim: () => void;
  onClose: () => void;
}) {
  const [data, setData] = useState<ContextAnalysisDto | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    api
      .getContextAnalysis(session.key)
      .then((res) => alive && setData(res))
      .catch((e) => alive && setErr(String(e)));
    return () => {
      alive = false;
    };
  }, [session.key]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const gaugeColor =
    (data?.pct ?? 0) >= 88
      ? "var(--danger-fg)"
      : (data?.pct ?? 0) >= 70
      ? "var(--warn-fg)"
      : "var(--accent)";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ background: "var(--backdrop)" }}
      onClick={onClose}
    >
      <div
        className="w-[680px] max-w-full max-h-[82vh] flex flex-col rounded-xl surface-elev overflow-hidden"
        style={{ boxShadow: "var(--shadow-modal)", border: "1px solid var(--border-strong)" }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-5 py-3.5 divider-b">
          <h2 className="text-[14.5px] font-semibold text-[var(--text-1)] truncate pr-4">
            上下文占用
          </h2>
          <button
            onClick={onClose}
            aria-label="关闭"
            className="w-7 h-7 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5 space-y-6">
          {err && (
            <div
              className="rounded-lg px-4 py-3 text-[13px]"
              style={{ background: "var(--danger-bg)", color: "var(--danger-fg)" }}
            >
              {err}
            </div>
          )}

          {!data && !err && (
            <div className="space-y-4">
              <div className="h-14 rounded-lg" style={{ background: "var(--skeleton)" }} />
              <div className="h-28 rounded-lg" style={{ background: "var(--skeleton)" }} />
            </div>
          )}

          {data && (
            <>
              {/* Dominant metric */}
              <div className="space-y-2.5">
                <div className="flex items-baseline justify-between gap-4">
                  <div className="flex items-baseline gap-2">
                    <span className="text-[22px] font-semibold font-code text-[var(--text-1)]">
                      {data.current_label}
                    </span>
                    <span className="text-[13px] font-code text-[var(--text-3)]">
                      / {data.window_label}
                    </span>
                  </div>
                  <div className="flex items-center gap-3 text-[12.5px] text-[var(--text-2)]">
                    <span className="font-code" style={{ color: gaugeColor }}>
                      {data.pct}%
                    </span>
                    {data.compactions > 0 && <span>已压缩 {data.compactions} 次</span>}
                  </div>
                </div>
                <div className="h-1.5 w-full rounded-full overflow-hidden" style={{ background: "var(--track)" }}>
                  <div
                    className="h-full rounded-full transition-all duration-300"
                    style={{ width: `${Math.max(2, data.pct)}%`, background: gaugeColor }}
                  />
                </div>
              </div>

              {/* Actionable bloat warning */}
              {data.waste.length > 0 && (
                <div
                  className="rounded-lg p-4 space-y-2.5"
                  style={{ background: "var(--warn-bg)" }}
                >
                  <div className="flex items-center justify-between gap-3">
                    <span className="text-[13px] font-medium" style={{ color: "var(--warn-fg)" }}>
                      可回收冗余载荷
                    </span>
                    {data.can_slim && (
                      <button
                        onClick={onSlim}
                        className="px-3 py-1.5 rounded-md btn-primary text-[12.5px] font-medium flex items-center gap-1.5 cursor-pointer shrink-0"
                      >
                        <Scissors className="w-3.5 h-3.5" />
                        生成瘦身副本
                      </button>
                    )}
                  </div>
                  <ul className="space-y-1 text-[12.5px] text-[var(--text-1)]">
                    {data.waste.map((w, i) => (
                      <li key={i}>{w}</li>
                    ))}
                  </ul>
                </div>
              )}

              {/* Breakdown */}
              <div className="grid grid-cols-1 md:grid-cols-2 gap-6">
                <div className="space-y-2.5">
                  <h3 className="text-[12.5px] font-medium text-[var(--text-2)]">构成</h3>
                  <div className="space-y-2.5">
                    {data.cats.map((c) => (
                      <div key={c.label} className="space-y-1">
                        <div className="flex items-center justify-between text-[12.5px]">
                          <span className="text-[var(--text-1)]">{c.label}</span>
                          <span className="text-[var(--text-3)] font-code">
                            {c.tokens_label} ({c.pct}%)
                          </span>
                        </div>
                        <div className="h-1 rounded-full overflow-hidden" style={{ background: "var(--track)" }}>
                          <div
                            className="h-full rounded-full"
                            style={{ width: `${Math.max(2, c.pct)}%`, background: "var(--accent)" }}
                          />
                        </div>
                      </div>
                    ))}
                  </div>
                </div>

                {data.tools.length > 0 && (
                  <div className="space-y-2.5">
                    <h3 className="text-[12.5px] font-medium text-[var(--text-2)]">工具输出</h3>
                    <div className="space-y-1.5">
                      {data.tools.map((t) => (
                        <div
                          key={t.name}
                          className="flex items-center justify-between text-[12.5px] py-0.5"
                        >
                          <span className="truncate font-code text-[var(--text-1)] pr-3">
                            {t.name}
                          </span>
                          <span className="text-[var(--text-3)] font-code shrink-0">
                            {t.tokens_label} ({t.count})
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </div>

              {/* Largest items */}
              {data.top.length > 0 && (
                <div className="space-y-2">
                  <h3 className="text-[12.5px] font-medium text-[var(--text-2)]">最大单条记录</h3>
                  <div className="divide-y divide-[var(--border)]">
                    {data.top.slice(0, 6).map((item, i) => (
                      <div key={i} className="flex items-center gap-3 py-2 text-[12.5px]">
                        <span className="w-14 text-right font-code text-[var(--text-1)] shrink-0">
                          {item.tokens_label}
                        </span>
                        <span className="w-24 truncate text-[var(--text-2)] shrink-0">
                          {item.what}
                        </span>
                        <span className="truncate text-[var(--text-3)]">{item.preview}</span>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}

export function HandoffModal({
  session,
  targets,
  initialTarget,
  onExecuted,
  onClose,
}: {
  session: SessionDto;
  targets: ClientInfo[];
  initialTarget: string;
  onExecuted: (msg: string, cmd?: string) => void;
  onClose: () => void;
}) {
  const [target, setTarget] = useState(initialTarget);
  const [preview, setPreview] = useState<HandoffPreviewDto | null>(null);
  const [loading, setLoading] = useState(true);
  const [running, setRunning] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setErr(null);
    api
      .previewHandoff(session.key, target)
      .then((res) => {
        if (!alive) return;
        setPreview(res);
        setLoading(false);
      })
      .catch((e) => {
        if (!alive) return;
        setErr(String(e));
        setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [session.key, target]);

  const confirm = async () => {
    if (loading || running || !preview) return;
    setRunning(true);
    try {
      const res = await api.executeHandoff(session.key, target);
      if (res.launch_error) {
        onExecuted(`${res.summary}，终端未自动弹出`, res.command);
      } else {
        onExecuted(`${res.summary}，已在新终端启动`, res.command);
      }
      onClose();
    } catch (e) {
      setErr(String(e));
      setRunning(false);
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        e.stopPropagation();
        const i = targets.findIndex((t) => t.key === target);
        if (targets.length > 1) setTarget(targets[(i + 1) % targets.length].key);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        e.stopPropagation();
        const i = targets.findIndex((t) => t.key === target);
        if (targets.length > 1) setTarget(targets[(i - 1 + targets.length) % targets.length].key);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [targets, target, onClose]);

  const activeTarget = targets.find((t) => t.key === target);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ background: "var(--backdrop)" }}
      onClick={onClose}
    >
      <div
        className="w-[760px] max-w-full h-[80vh] flex flex-col rounded-xl surface-elev overflow-hidden"
        style={{ boxShadow: "var(--shadow-modal)", border: "1px solid var(--border-strong)" }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-5 py-3.5 divider-b">
          <h2 className="text-[14.5px] font-semibold text-[var(--text-1)]">交接会话</h2>
          <button
            onClick={onClose}
            aria-label="关闭"
            className="w-7 h-7 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Target selector + concise inline facts */}
        <div className="px-5 py-3 divider-b flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-1.5 flex-wrap">
            {targets.map((t) => {
              const active = t.key === target;
              return (
                <button
                  key={t.key}
                  onClick={() => setTarget(t.key)}
                  className={`flex items-center gap-2 px-3 py-1.5 rounded-lg text-[13px] font-medium transition cursor-pointer ${
                    active ? "row-selected text-[var(--text-1)]" : "btn-quiet"
                  }`}
                >
                  <ClientLogo client={t.key} size={14} />
                  <span>{t.label}</span>
                </button>
              );
            })}
          </div>

          {preview && !loading && (
            <div className="flex items-center gap-4 text-[12px] text-[var(--text-2)] font-code">
              <span title={preview.native_mode ? "直接写入目标原生会话记录，不生成临时文件" : "以单文件交接包直传"}>
                {preview.native_mode ? `原生写入 (${preview.turns} 轮)` : "单文件直传"}
              </span>
              <span>
                保留 {preview.included}/{preview.total} 段
              </span>
              <span>{preview.tokens_label}</span>
              {preview.redactions > 0 && (
                <span style={{ color: "var(--warn-fg)" }}>遮盖 {preview.redactions} 处密钥</span>
              )}
            </div>
          )}
        </div>

        {/* Preview document */}
        <div className="flex-1 overflow-y-auto p-5 surface-stage selectable">
          {err && (
            <div
              className="rounded-lg px-4 py-3 text-[13px]"
              style={{ background: "var(--danger-bg)", color: "var(--danger-fg)" }}
            >
              {err}
            </div>
          )}
          {loading && (
            <div className="space-y-3">
              <div className="h-4 w-2/5 rounded" style={{ background: "var(--skeleton)" }} />
              <div className="h-4 w-4/5 rounded" style={{ background: "var(--skeleton)" }} />
              <div className="h-4 w-3/4 rounded" style={{ background: "var(--skeleton)" }} />
              <div className="h-4 w-5/6 rounded" style={{ background: "var(--skeleton)" }} />
            </div>
          )}
          {!loading && preview && (
            <pre className="whitespace-pre-wrap break-words text-[12.5px] leading-relaxed text-[var(--text-2)] font-code">
              {preview.text}
            </pre>
          )}
        </div>

        <div className="flex items-center justify-end gap-2 px-5 py-3 divider-t surface-elev">
          <button
            onClick={onClose}
            className="px-3.5 py-1.5 rounded-lg text-[13px] btn-quiet cursor-pointer"
          >
            取消
          </button>
          <button
            disabled={loading || running || !preview}
            onClick={() => void confirm()}
            className="px-4 py-1.5 rounded-lg btn-primary font-medium text-[13px] cursor-pointer flex items-center gap-1.5"
          >
            {running && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
            {running ? "正在交接…" : `交接到 ${activeTarget?.label ?? target}`}
          </button>
        </div>
      </div>
    </div>
  );
}

export function EnvironmentModal({
  env,
  checking,
  installing,
  discovering,
  installErr,
  onCheckRemote,
  onInstallKernel,
  onDiscoverProjects,
  onClose,
}: {
  env: EnvStatusDto | null;
  checking: boolean;
  installing: boolean;
  discovering: boolean;
  installErr: string | null;
  onCheckRemote: () => void;
  onInstallKernel: () => void;
  onDiscoverProjects: () => void;
  onClose: () => void;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const kernelActionLabel = !env?.cli_installed
    ? "拉取并安装命令行内核"
    : env.latest_version && env.cli_version && env.latest_version !== env.cli_version
    ? `更新至 v${env.latest_version}`
    : "重新拉取最新内核";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ background: "var(--backdrop)" }}
      onClick={onClose}
    >
      <div
        className="w-[560px] max-w-full max-h-[82vh] flex flex-col rounded-xl surface-elev overflow-hidden"
        style={{ boxShadow: "var(--shadow-modal)", border: "1px solid var(--border-strong)" }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-5 py-3.5 divider-b">
          <h2 className="text-[14.5px] font-semibold text-[var(--text-1)]">环境与内核</h2>
          <button
            onClick={onClose}
            aria-label="关闭"
            className="w-7 h-7 rounded-md flex items-center justify-center btn-quiet cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5 space-y-6">
          {/* Core & CLI kernel */}
          <div className="space-y-3">
            <div className="flex items-center justify-between">
              <h3 className="text-[12.5px] font-medium text-[var(--text-2)]">内核状态</h3>
              <button
                disabled={checking}
                onClick={onCheckRemote}
                className="text-[12px] btn-quiet px-2 py-1 rounded-md flex items-center gap-1.5 cursor-pointer"
              >
                <RefreshCw className={`w-3 h-3 ${checking ? "animate-spin" : ""}`} />
                检查更新
              </button>
            </div>

            <div className="divide-y divide-[var(--border)]">
              <div className="flex items-center justify-between py-2.5 text-[13px]">
                <span className="text-[var(--text-1)]">内置核心引擎</span>
                <span className="font-code text-[12.5px]" style={{ color: "var(--ok-fg)" }}>
                  v{env?.core_version ?? "1.4.0"} 就绪
                </span>
              </div>

              <div className="flex items-center justify-between py-2.5 text-[13px] gap-4">
                <div className="min-w-0">
                  <div className="text-[var(--text-1)]">命令行内核 (teri)</div>
                  {env?.cli_path && (
                    <div
                      className="text-[11.5px] font-code text-[var(--text-3)] truncate mt-0.5"
                      title={env.cli_path}
                    >
                      {env.cli_path}
                    </div>
                  )}
                </div>

                <div className="flex items-center gap-3 shrink-0">
                  {env?.cli_installed ? (
                    <span className="font-code text-[12.5px] text-[var(--text-2)]">
                      v{env.cli_version ?? "未知"}
                    </span>
                  ) : (
                    <span className="text-[12.5px]" style={{ color: "var(--warn-fg)" }}>
                      未安装
                    </span>
                  )}
                  <button
                    disabled={installing}
                    onClick={onInstallKernel}
                    className={`px-3 py-1.5 rounded-lg text-[12.5px] font-medium flex items-center gap-1.5 cursor-pointer ${
                      env?.needs_kernel_action ? "btn-primary" : "btn-quiet surface-subtle"
                    }`}
                  >
                    {installing ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <Download className="w-3.5 h-3.5" />
                    )}
                    {installing ? "拉取中…" : kernelActionLabel}
                  </button>
                </div>
              </div>
            </div>

            {installErr && (
              <div
                className="rounded-lg px-3.5 py-2.5 text-[12.5px]"
                style={{ background: "var(--danger-bg)", color: "var(--danger-fg)" }}
              >
                {installErr}
              </div>
            )}
          </div>

          {/* Detected clients */}
          <div className="space-y-2.5">
            <h3 className="text-[12.5px] font-medium text-[var(--text-2)]">本机 AI 客户端</h3>
            <div className="divide-y divide-[var(--border)]">
              {(env?.clients ?? []).map((c) => (
                <div key={c.key} className="flex items-center justify-between py-2 text-[13px]">
                  <div className="flex items-center gap-2.5">
                    <ClientLogo client={c.key} size={15} />
                    <span className="text-[var(--text-1)]">{c.label}</span>
                  </div>
                  <div className="flex items-center gap-4 text-[12.5px]">
                    <span className="font-code text-[var(--text-3)]">
                      {c.session_count} 会话
                    </span>
                    <span
                      className="w-12 text-right inline-flex items-center justify-end gap-1"
                      style={{ color: c.installed ? "var(--ok-fg)" : "var(--text-3)" }}
                    >
                      {c.installed ? (
                        <>
                          <Check className="w-3.5 h-3.5" />
                          已就绪
                        </>
                      ) : (
                        "未检测"
                      )}
                    </span>
                  </div>
                </div>
              ))}
            </div>
          </div>

          {/* Auto project discovery */}
          <div className="flex items-center justify-between pt-2 divider-t">
            <span className="text-[13px] text-[var(--text-1)]">扫描本机历史记录并导入工作区</span>
            <button
              disabled={discovering}
              onClick={onDiscoverProjects}
              className="px-3 py-1.5 rounded-lg surface-subtle btn-quiet text-[12.5px] font-medium flex items-center gap-1.5 cursor-pointer"
            >
              {discovering ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <FolderSearch className="w-3.5 h-3.5" />
              )}
              {discovering ? "扫描中…" : "发现本机项目"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function InputModal({
  title,
  label,
  placeholder,
  initialValue = "",
  submitLabel,
  onSubmit,
  onClose,
}: {
  title: string;
  label: string;
  placeholder: string;
  initialValue?: string;
  submitLabel: string;
  onSubmit: (value: string) => Promise<void> | void;
  onClose: () => void;
}) {
  const [val, setVal] = useState(initialValue);
  const [err, setErr] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!val.trim()) return;
    try {
      await onSubmit(val.trim());
      onClose();
    } catch (error) {
      setErr(String(error));
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ background: "var(--backdrop)" }}
      onClick={onClose}
    >
      <form
        onSubmit={submit}
        className="w-[440px] max-w-full rounded-xl surface-elev overflow-hidden"
        style={{ boxShadow: "var(--shadow-modal)", border: "1px solid var(--border-strong)" }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-5 pt-4 pb-2">
          <h3 className="text-[14.5px] font-semibold text-[var(--text-1)]">{title}</h3>
        </div>
        <div className="px-5 pb-4 space-y-1.5">
          <label className="block text-[12.5px] text-[var(--text-2)]">{label}</label>
          <input
            ref={inputRef}
            value={val}
            onChange={(e) => setVal(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              }
            }}
            placeholder={placeholder}
            className="w-full rounded-lg surface-stage px-3 py-2 text-[13.5px] text-[var(--text-1)] outline-none focus:ring-2 focus:ring-[var(--accent)]"
            style={{ border: "1px solid var(--border-strong)" }}
          />
          {err && (
            <div className="text-[12px]" style={{ color: "var(--danger-fg)" }}>
              {err}
            </div>
          )}
        </div>
        <div className="flex items-center justify-end gap-2 px-5 py-3 divider-t">
          <button
            type="button"
            onClick={onClose}
            className="px-3.5 py-1.5 rounded-lg text-[13px] btn-quiet cursor-pointer"
          >
            取消
          </button>
          <button
            type="submit"
            className="px-4 py-1.5 rounded-lg btn-primary font-medium text-[13px] cursor-pointer"
          >
            {submitLabel}
          </button>
        </div>
      </form>
    </div>
  );
}

export function GlobalSearchModal({
  onSelectSession,
  onClose,
}: {
  onSelectSession: (sessionKey: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHitDto[]>([]);
  const [idx, setIdx] = useState(0);
  const [searching, setSearching] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    const q = query.trim();
    if (q.length < 2) {
      setHits([]);
      setSearching(false);
      return;
    }
    let alive = true;
    setSearching(true);
    const timer = setTimeout(() => {
      api
        .searchSessions(q, null)
        .then((res) => {
          if (!alive) return;
          setHits(res);
          setIdx(0);
          setSearching(false);
        })
        .catch(() => alive && setSearching(false));
    }, 150);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [query]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center pt-[12vh] p-4"
      style={{ background: "var(--backdrop)" }}
      onClick={onClose}
    >
      <div
        className="w-[640px] max-w-full max-h-[68vh] flex flex-col rounded-xl surface-elev overflow-hidden"
        style={{ boxShadow: "var(--shadow-modal)", border: "1px solid var(--border-strong)" }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-3 px-4 py-3 divider-b">
          <Search className="w-4 h-4 text-[var(--text-3)] shrink-0" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setIdx((c) => Math.min(Math.max(hits.length - 1, 0), c + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setIdx((c) => Math.max(0, c - 1));
              } else if (e.key === "Enter" && hits[idx]) {
                e.preventDefault();
                onSelectSession(hits[idx].key);
                onClose();
              }
            }}
            placeholder="搜索全部会话内容…"
            className="flex-1 bg-transparent text-[14px] text-[var(--text-1)] outline-none placeholder:text-[var(--text-3)]"
          />
          {searching && <Loader2 className="w-4 h-4 animate-spin text-[var(--text-3)]" />}
        </div>

        <div className="flex-1 overflow-y-auto p-1.5 space-y-0.5">
          {hits.length === 0 ? (
            <div className="py-10 text-center text-[13px] text-[var(--text-3)]">
              {query.trim().length < 2
                ? "输入至少两个字符开始搜索"
                : searching
                ? "正在搜索…"
                : "未找到匹配记录"}
            </div>
          ) : (
            hits.map((h, i) => {
              const active = i === idx;
              return (
                <button
                  key={`${h.key}-${i}`}
                  onMouseEnter={() => setIdx(i)}
                  onClick={() => {
                    onSelectSession(h.key);
                    onClose();
                  }}
                  className={`w-full text-left px-3 py-2.5 rounded-lg space-y-1 cursor-pointer ${
                    active ? "row-selected" : "row-interactive"
                  }`}
                >
                  <div className="flex items-center gap-2">
                    <ClientLogo client={h.client} size={14} />
                    <span className="truncate font-medium text-[13px] text-[var(--text-1)]">
                      {h.title}
                    </span>
                    <span className="ml-auto text-[11.5px] text-[var(--text-3)] shrink-0">
                      {h.ts_label}
                    </span>
                  </div>
                  <div className="truncate text-[12px] text-[var(--text-2)] pl-5">
                    {h.snippet}
                  </div>
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
