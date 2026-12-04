"use client";

import { useRouter } from "next/navigation";

export default function VersionSelect({ version, versions, latest, slug, available }: { version: string; versions: string[]; latest: string; slug: string; available: Record<string, string[]> }) {
  const router = useRouter();
  return (
    <label className="flex items-center gap-2 font-mono text-[11px] text-faint">
      {/* fixme: placeholder copy */}
      <span>version</span>
      <select
        value={version}
        onChange={(event) => {
          const next = event.target.value;
          const target = available[next]?.includes(slug) ? slug : (available[next]?.[0] ?? "");
          router.push(next === latest ? `/docs/${target}` : `/docs/${next}/${target}`);
        }}
        className="border border-border bg-panel px-1.5 py-[3px] font-mono text-[11px] text-text2 outline-none hover:border-faint"
      >
        {versions.map((v) => (
          <option key={v} value={v}>
            {v}
            {v === latest ? " (latest)" : ""}
          </option>
        ))}
      </select>
    </label>
  );
}
