import React, { useState } from "react";
import { Check, Copy } from "lucide-react";

function renderInline(text: string): React.ReactNode[] {
  const out: React.ReactNode[] = [];
  // Match inline code, markdown links, bold, or italic cleanly
  const tokenRe = /(`[^`\n]+`)|(\[([^\]]+)\]\(([^)\s]+)\))|(\*\*([^*\n]+)\*\*)/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let k = 0;

  while ((m = tokenRe.exec(text)) !== null) {
    if (m.index > last) {
      out.push(text.slice(last, m.index));
    }
    if (m[1]) {
      const code = m[1].slice(1, -1);
      out.push(
        <code
          key={k++}
          className="px-1.5 py-0.5 rounded surface-subtle font-code text-[12px] text-[var(--text-1)]"
        >
          {code}
        </code>
      );
    } else if (m[2]) {
      const label = m[3];
      const href = m[4];
      const isWeb = /^https?:\/\//i.test(href);
      out.push(
        isWeb ? (
          <a
            key={k++}
            href={href}
            target="_blank"
            rel="noreferrer"
            className="underline decoration-[var(--border-strong)] underline-offset-2 text-[var(--accent-text)] hover:decoration-current"
          >
            {label}
          </a>
        ) : (
          <span
            key={k++}
            title={href}
            className="px-1.5 py-0.5 rounded surface-subtle font-code text-[12px] text-[var(--accent-text)]"
          >
            {label}
          </span>
        )
      );
    } else if (m[5]) {
      out.push(
        <strong key={k++} className="font-semibold text-[var(--text-1)]">
          {m[6]}
        </strong>
      );
    }
    last = m.index + m[0].length;
  }

  if (last < text.length) {
    out.push(text.slice(last));
  }
  return out;
}

function CodeBlock({ lang, code }: { lang: string; code: string }) {
  const [copied, setCopied] = useState(false);

  const copy = () => {
    void navigator.clipboard.writeText(code);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1400);
  };

  return (
    <div className="my-2.5 rounded-lg surface-subtle overflow-hidden">
      <div className="flex items-center justify-between px-3 py-1.5 divider-b text-[11px] text-[var(--text-3)]">
        <span className="font-code">{lang || "code"}</span>
        <button
          onClick={copy}
          className="inline-flex items-center gap-1 btn-quiet px-1.5 py-0.5 rounded cursor-pointer"
        >
          {copied ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
          {copied ? "已复制" : "复制"}
        </button>
      </div>
      <pre className="p-3 overflow-x-auto text-[12px] leading-relaxed font-code text-[var(--text-1)]">
        {code}
      </pre>
    </div>
  );
}

/**
 * Lightweight, zero-bloat Markdown renderer for assistant prose in the conversation stage.
 */
export function MarkdownView({ text }: { text: string }) {
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  const blocks: React.ReactNode[] = [];
  let i = 0;
  let key = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Fenced code block
    const fence = line.match(/^\s*```(\S*)\s*$/);
    if (fence) {
      const lang = fence[1] ?? "";
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !/^\s*```\s*$/.test(lines[i])) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push(<CodeBlock key={key++} lang={lang} code={codeLines.join("\n")} />);
      continue;
    }

    // Blank line
    if (!line.trim()) {
      i++;
      continue;
    }

    // Horizontal rule
    if (/^\s*[-*_]{3,}\s*$/.test(line)) {
      blocks.push(<hr key={key++} className="my-3 border-0 border-t border-[var(--border)]" />);
      i++;
      continue;
    }

    // Heading
    const heading = line.match(/^(#{1,4})\s+(.+)$/);
    if (heading) {
      const lvl = heading[1].length;
      const cls =
        lvl <= 2
          ? "text-[14.5px] font-semibold text-[var(--text-1)] mt-3 mb-1"
          : "text-[13.5px] font-semibold text-[var(--text-1)] mt-2.5 mb-1";
      blocks.push(
        <div key={key++} className={cls}>
          {renderInline(heading[2])}
        </div>
      );
      i++;
      continue;
    }

    // Unordered list
    if (/^\s*[-*•]\s+/.test(line)) {
      const items: React.ReactNode[] = [];
      while (i < lines.length && /^\s*[-*•]\s+/.test(lines[i])) {
        const content = lines[i].replace(/^\s*[-*•]\s+/, "");
        items.push(
          <li key={i} className="leading-[1.68]">
            {renderInline(content)}
          </li>
        );
        i++;
      }
      blocks.push(
        <ul key={key++} className="list-disc pl-5 space-y-1 my-1.5">
          {items}
        </ul>
      );
      continue;
    }

    // Ordered list (preserve explicit starting number across interleaved lists)
    const ordMatch = line.match(/^\s*(\d+)[.)]\s+/);
    if (ordMatch) {
      const startNum = Number(ordMatch[1]) || 1;
      const items: React.ReactNode[] = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
        const content = lines[i].replace(/^\s*\d+[.)]\s+/, "");
        items.push(
          <li key={i} className="leading-[1.68]">
            {renderInline(content)}
          </li>
        );
        i++;
      }
      blocks.push(
        <ol key={key++} start={startNum} className="list-decimal pl-5 space-y-1 my-1.5">
          {items}
        </ol>
      );
      continue;
    }

    // Blockquote
    if (/^\s*>\s?/.test(line)) {
      const qLines: string[] = [];
      while (i < lines.length && /^\s*>\s?/.test(lines[i])) {
        qLines.push(lines[i].replace(/^\s*>\s?/, ""));
        i++;
      }
      blocks.push(
        <blockquote
          key={key++}
          className="my-2 pl-3.5 text-[var(--text-2)] border-l-2 border-[var(--border-strong)] space-y-1"
        >
          {qLines.map((ql, idx) => (
            <p key={idx}>{renderInline(ql)}</p>
          ))}
        </blockquote>
      );
      continue;
    }

    // Paragraph (coalesce consecutive plain lines)
    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^\s*(```|#{1,4}\s|[-*•]\s|\d+[.)]\s|>\s?|[-*_]{3,}\s*$)/.test(lines[i])
    ) {
      para.push(lines[i]);
      i++;
    }
    blocks.push(
      <p key={key++} className="leading-[1.7] my-1.5 whitespace-pre-wrap break-words">
        {renderInline(para.join("\n"))}
      </p>
    );
  }

  return <div className="text-[13.5px] text-[var(--text-1)]">{blocks}</div>;
}
