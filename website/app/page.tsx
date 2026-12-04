import Link from "next/link";
import Code from "./components/code";
import Install from "./components/install";
import Usage from "./components/usage";
import { GithubMark } from "./components/icons";

const SCRIPT = `
import { launch, expect } from "testingterm";

const t = launch("git ls-files | fzf");
await t.type("src");
await t.press("Down", { count: 2 });
await expect(t).toHaveText("window.rs");
await t.screenshot();
`;

const RUN = `
$ testingterm run check.mjs --video on
✓ check.mjs (316ms)
    $TMPDIR/testingterm/run-2026-12-04_20-22-46-56114/check/git-3ryg-01.png
    $TMPDIR/testingterm/run-2026-12-04_20-22-46-56114/check/git-3ryg.mp4
`;

const ONE_CALL = `
$ testingterm run -e '
    const t = launch("ls")
    await expect(t).toHaveText("package.json")
    await t.screenshot()'
`;

export default function Home() {
  return (
    <div className="relative w-full overflow-hidden">
      <div className="rails" aria-hidden>
        <div />
      </div>

      <div className="relative z-10 mx-auto max-w-[720px] px-5 sm:px-8">
        <header className="flex items-center justify-between pt-7 text-[13px]">
          <Link href="/" className="tracking-tight text-text">
            testingterm
          </Link>
          <span className="flex items-center gap-5">
            <Link href="/docs" className="text-muted transition-colors hover:text-text">
              {/* fixme: placeholder copy */}
              Docs
            </Link>
            <a
              href="https://github.com/zenbu-labs/testingterm"
              target="_blank"
              rel="noreferrer"
              // fixme: placeholder copy
              aria-label="testingterm on GitHub"
              title="zenbu-labs/testingterm"
              className="flex items-center text-faint transition-colors hover:text-text"
            >
              <GithubMark />
            </a>
          </span>
        </header>

        <main>
          <section className="pt-14 sm:pt-20">
            <h1 className="text-[20px] leading-[1.22] font-medium tracking-[-0.02em] text-text sm:text-[26px]">
              {/* fixme: placeholder copy */}
              A terminal for agents to test{" "}
              <span className="keyword">
                terminal apps
                <span className="caret" aria-hidden />
              </span>
            </h1>
            <p className="mt-4 max-w-[540px] text-[13.5px] leading-[1.7] text-muted">
              Let your agent test terminal apps inside its own fast headless terminal. NPM package available for usage in CI.
            </p>
            <div className="mt-9 w-[480px] max-w-full">
              <Install />
            </div>
          </section>

          <section className="hairline mt-24">
            {/* fixme: placeholder copy */}
            <h2 className="text-[15px] font-medium tracking-[-0.01em] text-text">Write a script</h2>
            {/* fixme: placeholder copy */}
            <p className="mt-3 max-w-[560px] text-[13px] leading-[1.75] text-muted">
              Assertions wait for the screen instead of sleeping, and text locators click the right cell. Run it and get
              the results, plus every screenshot and video, in one call.
            </p>
            <div className="mt-5 flex flex-col gap-3">
              <Code code={SCRIPT} lang="js" title="check.mjs" />
              <Code code={RUN} lang="sh" />
              <Code code={ONE_CALL} lang="sh" />
            </div>
            {/* fixme: placeholder copy */}
            <p className="mt-4 max-w-[560px] text-[13px] leading-[1.75] text-muted">
              It is fast: a trivial run that launches a program, waits for its output and takes a screenshot finishes in
              well under 100ms.
            </p>
          </section>

          <section className="hairline mt-24">
            <Usage />
          </section>

        </main>

        <footer className="hairline mt-24 flex items-center justify-between pb-12">
          {/* fixme: placeholder copy */}
          <span className="font-mono text-[11px] text-faint">© 2026 Zenbu Labs</span>
          <span className="flex items-center gap-5">
            <a href="mailto:rob@zenbu.dev" className="font-mono text-[11px] text-faint transition-colors hover:text-text2">
              {/* fixme: placeholder copy */}
              contact
            </a>
            <a
              href="https://github.com/zenbu-labs/testingterm"
              target="_blank"
              rel="noreferrer"
              // fixme: placeholder copy
              aria-label="testingterm on GitHub"
              title="zenbu-labs/testingterm"
              className="flex items-center text-faint transition-colors hover:text-text2"
            >
              <GithubMark size={14} />
            </a>
          </span>
        </footer>
      </div>
    </div>
  );
}
