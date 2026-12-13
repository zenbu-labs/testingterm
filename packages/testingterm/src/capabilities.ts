import type { Capabilities, CapabilityPreset, CapabilitiesOption } from "./types.ts";

export type ResolvedCapabilities = Required<Omit<Capabilities, "preset" | "term" | "xtversion">> & { term?: string; xtversion?: string };

const FULL: ResolvedCapabilities = {
  colors: "truecolor",
  mouse: true,
  bracketedPaste: true,
  focusEvents: true,
  synchronizedOutput: true,
  alternateScreen: true,
  kittyKeyboard: true,
  kittyGraphics: true,
  clipboard: true,
  clipboardRead: false,
  kittyClipboard: true,
  programResume: false,
  programStatus: true,
  hyperlinks: true,
  title: true,
  graphemes: true,
};

const PRESETS: Record<CapabilityPreset, Partial<Capabilities>> = {
  full: {},
  xterm: { xtversion: "XTerm(414)", kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, synchronizedOutput: false, graphemes: false },
  "apple-terminal": { xtversion: "", colors: 256, kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, synchronizedOutput: false, clipboard: false, hyperlinks: false, graphemes: false },
  tmux: { term: "tmux-256color", xtversion: "tmux 3.8", kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, graphemes: false },
  basic: { term: "xterm", xtversion: "", colors: 16, kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, synchronizedOutput: false, bracketedPaste: false, focusEvents: false, clipboard: false, hyperlinks: false, graphemes: false },
  dumb: {
    term: "dumb",
    xtversion: "",
    colors: "none",
    mouse: false,
    bracketedPaste: false,
    focusEvents: false,
    synchronizedOutput: false,
    alternateScreen: false,
    kittyKeyboard: false,
    kittyGraphics: false,
    kittyClipboard: false,
    programStatus: false,
    clipboard: false,
    hyperlinks: false,
    title: false,
    graphemes: false,
  },
};

export const CAPABILITY_PRESETS = Object.keys(PRESETS) as CapabilityPreset[];

export function resolveCapabilities(option: CapabilitiesOption | undefined): ResolvedCapabilities {
  if (option === undefined) return { ...FULL };
  const spec: Capabilities = typeof option === "string" ? { preset: option } : option;
  const preset = spec.preset ?? "full";
  // fixme: placeholder copy
  if (!(preset in PRESETS)) throw new Error(`unknown capabilities preset "${preset}" (${CAPABILITY_PRESETS.join(", ")})`);
  const { preset: _, ...overrides } = spec;
  const defined = Object.fromEntries(Object.entries(overrides).filter(([, v]) => v !== undefined));
  return { ...FULL, ...PRESETS[preset], ...defined } as ResolvedCapabilities;
}
