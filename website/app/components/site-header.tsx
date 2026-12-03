import Link from "next/link";

import { GithubMark } from "./icons";

export default function SiteHeader() {
  return (
    <header className="border-b border-border-soft">
      <div className="mx-auto flex h-[52px] max-w-[880px] items-center justify-between px-5 sm:px-8">
        <Link href="/" className="flex items-center text-[14px] tracking-tight text-text">
          testingterm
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
    </header>
  );
}
