"use client";

import { useState } from "react";
import { CheckIcon, CopyIcon } from "./icons";

const CURL = "curl -fsSL https://testingterm.com/install | sh";
const NPM = "npm i -g testingterm";
// fixme: placeholder copy
const PROMPT =
  "Install testingterm (curl -fsSL https://testingterm.com/install | sh), run `testingterm setup --yes` to add its skill, then use it to test this project's terminal app and show me the video it records.";

const TABS = [
  // fixme: placeholder copy
  { id: "curl", label: "curl", text: CURL, prompt: "$" },
  // fixme: placeholder copy
  { id: "npm", label: "npm", text: NPM, prompt: "$" },
  // fixme: placeholder copy
  { id: "agent", label: "Agent prompt", text: PROMPT, prompt: ">" },
] as const;

type Tab = (typeof TABS)[number]["id"];

export default function Install() {
  const [tab, setTab] = useState<Tab>("curl");
  const [copied, setCopied] = useState(false);
  const active = TABS.find((t) => t.id === tab)!;
  const wraps = tab === "agent";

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

      <div
        className={`flex max-w-full border border-border bg-panel px-3.5 ${
          wraps ? "items-start py-2.5" : "h-[38px] items-center"
        }`}
      >
        <span className={`mr-[9px] text-ok ${wraps ? "leading-[19px]" : ""}`}>{active.prompt}</span>
        <code
          className={`flex-1 text-[11px] text-text2 sm:text-[12px] ${
            wraps ? "leading-[19px] whitespace-normal" : "overflow-x-auto whitespace-nowrap"
          }`}
        >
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
          } ${wraps ? "-mt-[3px]" : ""}`}
        >
          {copied ? <CheckIcon /> : <CopyIcon />}
        </button>
      </div>
    </div>
  );
}
