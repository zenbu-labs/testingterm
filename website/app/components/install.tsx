"use client";

import { useState } from "react";
import { CheckIcon, CopyIcon } from "./icons";

const TABS = [
  {
    id: "curl",
    label: "curl",
    lines: [{ text: "curl -fsSL https://testingterm.sh/install | sh", note: "" }],
  },
  {
    id: "npm",
    label: "npm",
    lines: [
      // fixme: placeholder copy
      { text: "npm install -g testingterm", note: "Install globally" },
      // fixme: placeholder copy
      { text: "npm install testingterm", note: "Install into your project" },
    ],
  },
] as const;

type Tab = (typeof TABS)[number]["id"];

function Line({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      return;
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  }

  return (
    <div className="flex h-[38px] max-w-full items-center px-3.5">
      <span className="mr-[9px] text-faint">$</span>
      <code className="flex-1 overflow-x-auto text-[11px] whitespace-nowrap text-text2 sm:text-[12px]">{text}</code>
      <button
        type="button"
        onClick={copy}
        // fixme: placeholder copy
        aria-label={copied ? "Copied" : `Copy ${text}`}
        // fixme: placeholder copy
        title={copied ? "Copied" : "Copy"}
        className={`ml-2.5 grid h-[26px] w-[26px] shrink-0 place-items-center transition-colors ${
          copied ? "text-ok" : "text-faint hover:text-text"
        }`}
      >
        {copied ? <CheckIcon /> : <CopyIcon />}
      </button>
    </div>
  );
}

export default function Install() {
  const [tab, setTab] = useState<Tab>("curl");
  const active = TABS.find((t) => t.id === tab)!;

  return (
    <div className="max-w-full">
      <div className="mb-2.5 flex gap-4 text-[12px]">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            onClick={() => setTab(t.id)}
            className={`transition-colors ${tab === t.id ? "text-text" : "text-faint hover:text-text2"}`}
          >
            {t.label}
          </button>
        ))}
      </div>

      <div className="flex max-w-full flex-col gap-4">
        {active.lines.map((line) => (
          <div key={line.text}>
            {line.note && <p className="mb-1.5 text-[11.5px] text-muted">{line.note}</p>}
            <div className="border border-border bg-panel">
              <Line text={line.text} />
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
