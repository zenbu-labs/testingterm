import fs from "node:fs";
import path from "node:path";

import { Marked, type Tokens } from "marked";
import { codeToHtml } from "shiki";

const ROOT = path.join(process.cwd(), "docs");
const CURRENT = "current";

export interface NavPage {
  slug: string;
  title: string;
  badge?: string;
}

export interface NavSection {
  title: string;
  pages: NavPage[];
}

export interface Heading {
  id: string;
  text: string;
  depth: number;
}

export interface Page {
  slug: string;
  version: string;
  title: string;
  description: string;
  html: string;
  headings: Heading[];
}

interface Versions {
  latest: string;
  versions: string[];
}

function readJson<T>(file: string): T {
  return JSON.parse(fs.readFileSync(file, "utf8")) as T;
}

export function versions(): Versions {
  return readJson<Versions>(path.join(ROOT, "versions.json"));
}

function folder(version: string): string {
  return version === versions().latest ? CURRENT : version;
}

function chain(version: string): string[] {
  const { versions: all } = versions();
  const index = all.indexOf(version);
  if (index === -1) throw new Error(`unknown docs version ${version}`);
  return all.slice(0, index + 1).reverse().map(folder);
}

function removed(dir: string): Set<string> {
  const file = path.join(ROOT, dir, "removed.json");
  return new Set(fs.existsSync(file) ? readJson<string[]>(file) : []);
}

export function resolveFile(version: string, name: string): string | null {
  for (const dir of chain(version)) {
    if (dir !== CURRENT && removed(dir).has(name)) return null;
    const file = path.join(ROOT, dir, name);
    if (fs.existsSync(file)) return file;
  }
  return null;
}

export function nav(version: string): NavSection[] {
  const file = resolveFile(version, "nav.json");
  if (!file) throw new Error(`docs ${version} has no nav.json`);
  return readJson<NavSection[]>(file);
}

export function slugs(version: string): string[] {
  return nav(version).flatMap((section) => section.pages.map((page) => page.slug));
}

function frontmatter(source: string): { data: Record<string, string>; body: string } {
  const match = /^---\n([\s\S]*?)\n---\n?/.exec(source);
  if (!match) return { data: {}, body: source };
  const data = Object.fromEntries(
    match[1]
      .split("\n")
      .map((line) => /^(\w+):\s*(.*)$/.exec(line))
      .filter((m): m is RegExpExecArray => m !== null)
      .map((m) => [m[1], m[2].replace(/^"(.*)"$/, "$1")]),
  );
  return { data, body: source.slice(match[0].length) };
}

function slugify(text: string): string {
  return text
    .toLowerCase()
    .replace(/<[^>]+>/g, "")
    .replace(/[`'"]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

export async function page(version: string, slug: string): Promise<Page | null> {
  if (!slugs(version).includes(slug)) return null;
  const file = resolveFile(version, `${slug}.md`);
  if (!file) return null;
  const { data, body } = frontmatter(fs.readFileSync(file, "utf8"));
  const headings: Heading[] = [];
  const highlighted = new Map<string, string>();
  const marked = new Marked({ gfm: true });
  marked.use({
    async: true,
    async walkTokens(token) {
      if (token.type !== "code") return;
      const code = token as Tokens.Code;
      const lang = code.lang === "sh" ? "shellsession" : code.lang || "text";
      highlighted.set(code.text, await codeToHtml(code.text, { lang, themes: { light: "github-light", dark: "github-dark" }, defaultColor: false }));
    },
    renderer: {
      heading({ tokens, depth }) {
        const text = this.parser.parseInline(tokens);
        const id = slugify(text);
        if (depth === 2 || depth === 3) headings.push({ id, text: text.replace(/<[^>]+>/g, ""), depth });
        return `<h${depth} id="${id}"><a href="#${id}">${text}</a></h${depth}>`;
      },
      code({ text }) {
        return `<div class="doc-code">${highlighted.get(text) ?? `<pre><code>${text}</code></pre>`}</div>`;
      },
      blockquote({ tokens }) {
        const inner = this.parser.parse(tokens);
        const match = /^<p>\[!(NOTE|TIP|WARNING|EXPERIMENTAL)\]\s*/.exec(inner);
        if (!match) return `<blockquote>${inner}</blockquote>`;
        const kind = match[1].toLowerCase();
        return `<div class="callout callout-${kind}"><div class="callout-label">${kind}</div>${inner.replace(/^<p>\[!(NOTE|TIP|WARNING|EXPERIMENTAL)\]\s*/, "<p>")}</div>`;
      },
      link({ href, tokens }) {
        const text = this.parser.parseInline(tokens);
        const external = /^https?:\/\//.test(href);
        const target = external ? href : href.startsWith("#") ? href : docHref(version, href.replace(/\.md$/, ""));
        return `<a href="${target}"${external ? ' target="_blank" rel="noreferrer"' : ""}>${text}</a>`;
      },
    },
  });
  const html = await marked.parse(body);
  return { slug, version, title: data.title ?? slug, description: data.description ?? "", html, headings };
}

export function docHref(version: string, slug: string): string {
  const latest = versions().latest;
  const [base, hash] = slug.split("#");
  const route = version === latest ? `/docs/${base}` : `/docs/${version}/${base}`;
  return hash ? `${route}#${hash}` : route;
}

export function parsePath(parts: string[] | undefined): { version: string; slug: string } | null {
  const { latest, versions: all } = versions();
  const segments = parts ?? [];
  const versioned = segments.length > 0 && all.includes(segments[0]);
  const version = versioned ? segments[0] : latest;
  const rest = versioned ? segments.slice(1) : segments;
  if (rest.length > 1) return null;
  const slug = rest[0] ?? slugs(version)[0];
  return { version, slug };
}

export function neighbors(version: string, slug: string): { previous: NavPage | null; next: NavPage | null } {
  const pages = nav(version).flatMap((section) => section.pages);
  const index = pages.findIndex((p) => p.slug === slug);
  return { previous: pages[index - 1] ?? null, next: pages[index + 1] ?? null };
}
