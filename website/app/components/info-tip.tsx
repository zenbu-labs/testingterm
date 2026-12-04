export default function InfoTip({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <span className="group relative inline-flex align-middle">
      <button
        type="button"
        aria-label={label}
        className="grid h-[16px] w-[16px] place-items-center rounded-full border border-border font-mono text-[10px] leading-none text-faint transition-colors hover:border-muted hover:text-text2 focus-visible:text-text2"
      >
        i
      </button>
      <span
        role="tooltip"
        className="pointer-events-none absolute top-1/2 left-full z-20 ml-2.5 w-[280px] -translate-y-1/2 rounded-[8px] border border-border bg-panel px-3 py-2.5 text-[12px] leading-[1.6] font-normal text-muted opacity-0 shadow-lg transition-opacity duration-150 group-focus-within:opacity-100 group-hover:opacity-100 max-sm:top-full max-sm:left-0 max-sm:mt-2 max-sm:ml-0 max-sm:translate-y-0"
      >
        {children}
      </span>
    </span>
  );
}
