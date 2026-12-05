import Link from "next/link";

import { GithubMark } from "./icons";
import { LogoMark } from "./sprites";

export default function SiteHeader({ wide = false }: { wide?: boolean }) {
  return (
    <header className="border-b border-border-soft">
      <div className={`mx-auto flex h-[52px] ${wide ? "max-w-[1180px]" : "max-w-[880px]"} items-center justify-between px-5 sm:px-8`}>
        <Link href="/" className="flex items-center gap-2 text-[14px] tracking-tight text-text">
          <LogoMark className="h-[16px] w-auto" />
          testingterm
        </Link>
        <div className="flex items-center gap-5">
        {/* fixme: placeholder copy */}
        <Link href="/docs" className="text-[13px] text-muted transition-colors hover:text-text">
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
        </div>
      </div>
    </header>
  );
}
