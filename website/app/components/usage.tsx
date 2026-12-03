const LINES = [
  // fixme: placeholder copy
  { cmd: "testingterm run <file>", note: "runs test scripts and prints results, screenshots and videos" },
  // fixme: placeholder copy
  { cmd: "testingterm run -e '<code>'", note: "runs a script inline, in one call" },
  // fixme: placeholder copy
  { cmd: "testingterm new -- <command>", note: "starts a program in a terminal you drive step by step" },
  // fixme: placeholder copy
  { cmd: "testingterm screen", note: "prints the screen's text, cursor and modes" },
  // fixme: placeholder copy
  { cmd: "testingterm press / type", note: "sends keys and text like a person at a keyboard" },
  // fixme: placeholder copy
  { cmd: "testingterm click <x> <y>", note: "clicks a pixel, a cell, or --text on screen" },
  // fixme: placeholder copy
  { cmd: "testingterm wait --text <t>", note: "waits for text, a steady screen, quiet, or exit" },
  // fixme: placeholder copy
  { cmd: "testingterm screenshot", note: "saves a pixel-exact PNG" },
  // fixme: placeholder copy
  { cmd: "testingterm record start|stop", note: "records an MP4 with the pointer and keys drawn in" },
  // fixme: placeholder copy
  { cmd: "testingterm profile start|stop", note: "records output timing, CPU and memory for Perfetto" },
  // fixme: placeholder copy
  { cmd: "testingterm verify <claim>", note: "experimental: Claude Code or Codex checks the screen" },
  // fixme: placeholder copy
  { cmd: "testingterm setup", note: "installs the skill that teaches agents to use testingterm" },
  // fixme: placeholder copy
  { cmd: "testingterm upgrade", note: "upgrades to the latest release" },
];

export default function Usage() {
  return (
    <div className="divide-y divide-border-soft border-y border-border-soft">
      {LINES.map((l) => (
        <div key={l.cmd} className="flex flex-col gap-0.5 py-2.5 sm:flex-row sm:items-baseline sm:gap-6">
          <code className="font-mono text-[12px] whitespace-nowrap text-text2 sm:w-[260px] sm:shrink-0">
            <span className="text-ok">{l.cmd.split(" ")[0]}</span>
            {l.cmd.slice(l.cmd.indexOf(" "))}
          </code>
          <span className="text-[12.5px] text-muted">{l.note}</span>
        </div>
      ))}
    </div>
  );
}
