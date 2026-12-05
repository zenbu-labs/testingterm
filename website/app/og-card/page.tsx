import { notFound } from "next/navigation";
import { Scene } from "../components/hero-scene";
import { LogoMark } from "../components/sprites";

// Rendered to app/opengraph-image.png by scripts/og.mjs; never served in production.
export default function OgCard() {
  if (process.env.NODE_ENV === "production") notFound();
  return (
    <div className="fixed inset-0 z-50 flex h-[630px] w-[1200px] flex-col bg-bg px-[64px] pt-[52px]">
      <div className="flex items-center gap-5">
        <LogoMark className="h-[56px] w-auto" />
        <span className="text-[56px] leading-none font-medium tracking-[-0.03em] text-text">testingterm</span>
      </div>
      {/* fixme: placeholder copy */}
      <p className="mt-5 text-[26px] text-muted">A terminal for agents to test terminal apps</p>
      <div className="mt-auto mb-[30px] flex justify-center">
        <div className="w-[1100px] translate-x-[150px]">
          <Scene t={1} tick={6} allLit />
        </div>
      </div>
    </div>
  );
}
