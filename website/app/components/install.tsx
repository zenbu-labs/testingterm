"use client";

import { useState } from "react";
import { CheckIcon, CopyIcon } from "./icons";

const CURL = "curl -fsSL https://testingterm.com/install | sh";
const NPM = "npm i -g testingterm";

const TABS = [
  // fixme: placeholder copy
  { id: "curl", label: "curl", text: CURL, prompt: "$" },
  // fixme: placeholder copy
  { id: "npm", label: "npm", text: NPM, prompt: "$" },
] as const;

type Tab = (typeof TABS)[number]["id"];

export default function Install() {
  const [tab, setTab] = useState<Tab>("curl");
  const [copied, setCopied] = useState(false);
  const active = TABS.find((t) => t.id === tab)!;

  async function copy() {
    try {
      await navigator.clipboard.writeText(active.text);
    } catch {
      return;
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  }

  return (
    <div className="max-w-full">
      <div className="relative z-10 -mb-px flex text-[11px]">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            onClick={() => {
              setTab(t.id);
              setCopied(false);
            }}
            className={`border border-b-0 px-3 py-[5px] transition-colors ${
              tab === t.id ? "border-border bg-panel text-text2" : "border-transparent text-faint hover:text-text2"
            }`}
          >
            {t.label}
          </button>
        ))}
      </div>

      <div className="flex h-[38px] max-w-full items-center border border-border bg-panel px-3.5">
        <span className="mr-[9px] text-ok">{active.prompt}</span>
        <code className="flex-1 overflow-x-auto text-[11px] whitespace-nowrap text-text2 sm:text-[12px]">
          {active.text}
        </code>
        <button
          type="button"
          onClick={copy}
          // fixme: placeholder copy
          aria-label={copied ? "Copied" : "Copy"}
          // fixme: placeholder copy
          title={copied ? "Copied" : "Copy"}
          className={`ml-2.5 grid h-[26px] w-[26px] shrink-0 place-items-center border border-transparent transition-colors ${
            copied ? "text-ok" : "text-ok/65 hover:border-ok/35 hover:text-ok"
          }`}
        >
          {copied ? <CheckIcon /> : <CopyIcon />}
        </button>
      </div>
    </div>
  );
}
