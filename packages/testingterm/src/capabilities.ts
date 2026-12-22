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
  writeSize: 64,
};

const PRESETS: Record<CapabilityPreset, Partial<Capabilities>> = {
  full: {},
  xterm: { xtversion: "XTerm(414)", writeSize: 128, kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, synchronizedOutput: false, graphemes: false },
  "apple-terminal": { xtversion: "", writeSize: 0, colors: 256, kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, synchronizedOutput: false, clipboard: false, hyperlinks: false, graphemes: false },
  tmux: { term: "tmux-256color", xtversion: "tmux 3.8", writeSize: 16384, kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, graphemes: false },
  basic: { term: "xterm", xtversion: "", writeSize: 0, colors: 16, kittyKeyboard: false, kittyGraphics: false, kittyClipboard: false, programStatus: false, synchronizedOutput: false, bracketedPaste: false, focusEvents: false, clipboard: false, hyperlinks: false, graphemes: false },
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
    writeSize: 0,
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
  const { writeSize } = defined;
  // fixme: placeholder copy
  if (writeSize !== undefined && !(Number.isInteger(writeSize) && (writeSize as number) >= 0)) throw new Error(`capabilities.writeSize must be a whole number of bytes, 0 or more (got ${String(writeSize)})`);
  return { ...FULL, ...PRESETS[preset], ...defined } as ResolvedCapabilities;
}
