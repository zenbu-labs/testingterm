import Link from "next/link";
import Install from "./components/install";
import ReadingScene from "./components/reading-scene";
import UsedBy from "./components/used-by";
import HeroScene from "./components/hero-scene";
import { Tiles } from "./components/pixel";
import { LogoMark } from "./components/sprites";
import { GithubMark, NpmMark } from "./components/icons";

export default function Home() {
  return (
    <div className="relative w-full overflow-hidden">
      <div className="rails" aria-hidden>
        <div />
      </div>

      <div className="relative z-10 mx-auto max-w-[600px] px-5 sm:px-8">
        <header className="flex items-center justify-end gap-5 pt-7 text-[12px]">
          <Link href="/docs" className="text-muted transition-colors hover:text-text">
            {/* fixme: placeholder copy */}
            docs
          </Link>
          <a
            href="https://github.com/zenbu-labs/testingterm"
            target="_blank"
            rel="noreferrer"
            // fixme: placeholder copy
            aria-label="testingterm on GitHub"
            title="zenbu-labs/testingterm"
            className="flex items-center text-muted transition-colors hover:text-text"
          >
            <GithubMark size={14} />
          </a>
        </header>

        <main>
          <section className="min-h-[calc(100svh-46px)] pt-14 sm:pt-20">
            <h1 className="flex items-center gap-3.5 text-[28px] leading-none font-medium tracking-[-0.03em] text-text">
              <LogoMark className="h-[30px] w-auto" />
              testingterm
            </h1>
            <p className="mt-6 text-[14px] text-text">
              {/* fixme: placeholder copy */}
              A terminal for agents to test terminal apps
            </p>
            <p className="mt-2 max-w-[520px] text-[12.5px] leading-[1.7] text-muted">
              Let your agent test terminal apps inside its own fast headless terminal. NPM package available for usage in CI.
            </p>
            <div className="mt-9 w-[480px] max-w-full">
              <Install />
            </div>
            <div className="mt-14">
              <HeroScene />
            </div>
          </section>

          <section className="hairline mt-24">
            {/* fixme: placeholder copy */}
            <h2 className="text-[14px] font-medium text-text">Features</h2>
            <div className="mt-7">
              <Tiles />
            </div>
          </section>

          <section className="hairline mt-24">
            {/* fixme: placeholder copy */}
            <h2 className="text-[14px] font-medium text-text">Used by</h2>
            <div className="mt-7">
              <UsedBy />
            </div>
          </section>

          <section className="hairline mt-24 flex flex-col items-center">
            <div className="w-full">
              <ReadingScene />
            </div>
            <Link href="/docs" className="mt-6 text-[13px] text-text2 transition-colors hover:text-text">
              {/* fixme: placeholder copy */}
              Read the docs →
            </Link>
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
              href="https://www.npmjs.com/package/testingterm"
              target="_blank"
              rel="noreferrer"
              // fixme: placeholder copy
              aria-label="testingterm on npm"
              title="npm"
              className="flex items-center text-faint transition-colors hover:text-text2"
            >
              <NpmMark />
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
