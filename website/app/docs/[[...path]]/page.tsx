import type { Metadata } from "next";
import Link from "next/link";
import { notFound } from "next/navigation";

import SiteHeader from "../../components/site-header";
import VersionSelect from "../../components/version-select";
import { docHref, nav, neighbors, page, parsePath, slugs, versions } from "../../../lib/docs";

export const dynamicParams = false;

export function generateStaticParams() {
  const { latest, versions: all } = versions();
  const params: { path: string[] }[] = [{ path: [] }];
  for (const version of all) {
    for (const slug of slugs(version)) params.push({ path: version === latest ? [slug] : [version, slug] });
    if (version !== latest) params.push({ path: [version] });
  }
  return params;
}

export async function generateMetadata({ params }: { params: Promise<{ path?: string[] }> }): Promise<Metadata> {
  const parsed = parsePath((await params).path);
  const doc = parsed && (await page(parsed.version, parsed.slug));
  if (!doc) return {};
  return { title: `${doc.title} · testingterm docs`, description: doc.description };
}

export default async function DocsPage({ params }: { params: Promise<{ path?: string[] }> }) {
  const parsed = parsePath((await params).path);
  if (!parsed) notFound();
  const { version, slug } = parsed;
  const doc = await page(version, slug);
  if (!doc) notFound();
  const { latest, versions: all } = versions();
  const sections = nav(version);
  const { previous, next } = neighbors(version, slug);
  const available = Object.fromEntries(all.map((v) => [v, slugs(v)]));

  return (
    <>
      <SiteHeader wide />
      <div className="mx-auto flex w-full max-w-[1180px] gap-10 px-5 sm:px-8">
        <aside className="sticky top-0 hidden h-screen w-[210px] shrink-0 overflow-y-auto py-8 md:block">
          <VersionSelect version={version} versions={all} latest={latest} slug={slug} available={available} />
          <nav className="mt-6 space-y-6">
            {sections.map((section) => (
              <div key={section.title}>
                <div className="mb-1.5 font-mono text-[10.5px] tracking-wide text-faint uppercase">{section.title}</div>
                <ul className="space-y-[1px]">
                  {section.pages.map((p) => {
                    const active = p.slug === slug;
                    return (
                      <li key={p.slug}>
                        <Link
                          href={docHref(version, p.slug)}
                          className={`flex items-center justify-between border-l px-3 py-[5px] text-[13px] transition-colors ${active ? "border-ok text-text" : "border-border-soft text-muted hover:border-faint hover:text-text2"}`}
                        >
                          <span>{p.title}</span>
                          {p.badge && <span className="font-mono text-[9.5px] tracking-wide text-faint uppercase">{p.badge}</span>}
                        </Link>
                      </li>
                    );
                  })}
                </ul>
              </div>
            ))}
          </nav>
        </aside>

        <main className="min-w-0 flex-1 py-8 sm:py-10">
          <div className="mb-6 space-y-3 md:hidden">
            <VersionSelect version={version} versions={all} latest={latest} slug={slug} available={available} />
            <details className="border border-border bg-panel">
              <summary className="cursor-pointer px-3.5 py-2 text-[13px] text-text2">
                {/* fixme: placeholder copy */}
                Menu <span className="text-faint">· {doc.title}</span>
              </summary>
              <nav className="space-y-4 border-t border-border-soft px-3.5 py-3">
                {sections.map((section) => (
                  <div key={section.title}>
                    <div className="mb-1 font-mono text-[10.5px] tracking-wide text-faint uppercase">{section.title}</div>
                    {section.pages.map((p) => (
                      <Link key={p.slug} href={docHref(version, p.slug)} className={`block py-[3px] text-[13px] ${p.slug === slug ? "text-text" : "text-muted"}`}>
                        {p.title}
                      </Link>
                    ))}
                  </div>
                ))}
              </nav>
            </details>
          </div>
          <div className="mb-7 border border-border bg-panel px-3.5 py-2.5 text-[12px] leading-[1.6] text-muted">
            {/* fixme: placeholder copy */}
            These docs were written by an AI agent. They were checked against the code, but may still contain mistakes; when in doubt, trust <code className="font-mono text-text2">testingterm --help</code> and the types.
          </div>
          {version !== latest && (
            <div className="mb-7 border border-border bg-panel px-3.5 py-2.5 text-[12px] text-muted">
              {/* fixme: placeholder copy */}
              You are reading the docs for {version}. <Link className="text-text2 underline decoration-border underline-offset-[3px] hover:text-ok" href={docHref(latest, slug)}>See the latest ({latest})</Link>.
            </div>
          )}
          <h1 className="text-[24px] font-medium tracking-[-0.02em] text-text">{doc.title}</h1>
          {doc.description && <p className="mt-2 text-[14px] leading-[1.7] text-muted">{doc.description}</p>}
          <article className="prose-doc mt-8" dangerouslySetInnerHTML={{ __html: doc.html }} />
          <div className="mt-14 flex justify-between gap-4 border-t border-border-soft pt-6 text-[13px]">
            {previous ? (
              <Link href={docHref(version, previous.slug)} className="text-muted hover:text-text">
                ← {previous.title}
              </Link>
            ) : (
              <span />
            )}
            {next && (
              <Link href={docHref(version, next.slug)} className="text-muted hover:text-text">
                {next.title} →
              </Link>
            )}
          </div>
        </main>

        <aside className="sticky top-0 hidden h-screen w-[180px] shrink-0 overflow-y-auto py-10 xl:block">
          {doc.headings.length > 0 && (
            <>
              {/* fixme: placeholder copy */}
              <div className="mb-2 font-mono text-[10.5px] tracking-wide text-faint uppercase">On this page</div>
              <ul className="space-y-1.5">
                {doc.headings.map((h) => (
                  <li key={h.id} className={h.depth === 3 ? "pl-3" : ""}>
                    <a href={`#${h.id}`} className="text-[12px] leading-[1.4] text-muted hover:text-text">
                      {h.text}
                    </a>
                  </li>
                ))}
              </ul>
            </>
          )}
        </aside>
      </div>
    </>
  );
}
