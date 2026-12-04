import Code from "./components/code";
import Install from "./components/install";
import SiteHeader from "./components/site-header";
import Usage from "./components/usage";
import VideoPlayer from "./components/video-player";
import { GithubMark } from "./components/icons";

const SCRIPT = `
import { launch, expect } from "testingterm";

const term = launch("node ship.mjs");
await expect(term).toHaveText("3 of 4 up");
await term.press("/");
await term.type("api");
await term.getByText("Deploy").click();
await expect(term).toHaveText("shipped api");
await term.screenshot();
`;

const RUN = `
$ testingterm run check.mjs --video on
✓ check.mjs (84ms)
    ./check/ship-01.png
    ./check/ship.mp4
`;

const ONE_CALL = `
$ testingterm run -e '
    const t = launch("ls")
    await expect(t).toHaveText("package.json")
    await t.screenshot()'
`;

function Section({ children, className = "" }: { children: React.ReactNode; className?: string }) {
  return (
    <div className={`grid grid-cols-1 gap-6 sm:grid-cols-[64px_1fr] sm:gap-8 ${className}`}>
      <div className="hidden sm:block" aria-hidden />
      <div className="min-w-0">{children}</div>
    </div>
  );
}

export default function Home() {
  return (
    <>
      <SiteHeader />

      <main className="mx-auto w-full max-w-[880px] px-5 sm:px-8">
        <Section className="py-16 sm:py-24">
          <h1 className="text-[20px] leading-[1.22] font-medium tracking-[-0.02em] text-text sm:text-[26px]">
            {/* fixme: placeholder copy */}
            A terminal for agents to test{" "}
            <span className="keyword">
              terminal apps
              <span className="caret" aria-hidden />
            </span>
          </h1>
          {/* fixme: placeholder copy */}
          <p className="mt-4 max-w-[540px] text-[13.5px] leading-[1.7] text-muted">
            Run any CLI or TUI in a real headless terminal, press keys, click, read the screen, and get back
            screenshots, videos and profiles. Script it in one call, or drive it step by step.
          </p>

          <div className="mt-9 w-[480px] max-w-full">
            <Install />
          </div>
        </Section>

        <div className="rule" aria-hidden />

        <Section className="py-12 sm:py-14">
          <VideoPlayer
            dark={{ src: "/demo-dark.mp4", poster: "/demo-dark-poster.webp", durationHint: 9.2 }}
            light={{ src: "/demo-light.mp4", poster: "/demo-light-poster.webp", durationHint: 9.6 }}
            ratio="1184 / 576"
          />
          {/* fixme: placeholder copy */}
          <p className="mt-2 text-[12px] text-faint">This video was recorded by testingterm while the script below ran.</p>
        </Section>

        <div className="rule" aria-hidden />

        <Section className="pt-12 sm:pt-14">
          {/* fixme: placeholder copy */}
          <h2 className="text-[15px] font-medium tracking-[-0.01em] text-text">Write a script</h2>
          {/* fixme: placeholder copy */}
          <p className="mt-3 max-w-[560px] text-[13px] leading-[1.75] text-muted">
            Assertions wait for the screen instead of sleeping, and text locators click the right cell. Run it and
            get the results, plus every screenshot and video, in one call.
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
        </Section>

        <div className="rule mt-12 sm:mt-14" aria-hidden />

        <Section className="pt-12 sm:pt-14">
          <Usage />
        </Section>

        <div className="rule mt-12 sm:mt-14" aria-hidden />

        <Section className="pt-12 sm:pt-14">
          {/* fixme: placeholder copy */}
          <h2 className="text-[15px] font-medium tracking-[-0.01em] text-text">How does it work?</h2>
          {/* fixme: placeholder copy */}
          <p className="mt-3 max-w-[560px] text-[13px] leading-[1.75] text-muted">
            testingterm runs your program on a pty inside{" "}
            <a
              href="https://github.com/ghostty-org/ghostty"
              target="_blank"
              rel="noreferrer"
              className="text-text2 underline decoration-border underline-offset-[3px] transition-colors hover:text-ok hover:decoration-ok/50"
            >
              libghostty
            </a>
            , the terminal core of Ghostty, and draws the screen itself, so screenshots and videos are exact and need no
            display. Add <code className="whitespace-nowrap text-text2">--headed</code> to watch a run in a window.
          </p>
        </Section>

        <footer className="rule mt-14 flex items-center justify-between py-8 sm:mt-20">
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
      </main>
    </>
  );
}
