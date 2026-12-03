import { codeToHtml } from "shiki";

export default async function Code({ code, lang, title }: { code: string; lang: "js" | "sh"; title?: string }) {
  const html = await codeToHtml(code.trim(), {
    lang: lang === "sh" ? "shellsession" : "js",
    themes: { light: "github-light", dark: "github-dark" },
    defaultColor: false,
  });
  return (
    <div className="max-w-full border border-border bg-panel">
      {title && (
        <div className="border-b border-border-soft px-3.5 py-[6px] font-mono text-[11px] text-faint">{title}</div>
      )}
      <div className="code overflow-x-auto px-3.5 py-3 text-[11.5px] leading-[19px] sm:text-[12px]" dangerouslySetInnerHTML={{ __html: html }} />
    </div>
  );
}
