import path from "node:path";
import { launch, expect } from "testingterm";

const theme = process.env.DEMO_THEME ?? "dark";
const out = path.resolve(import.meta.dirname, "out");
const app = path.join(import.meta.dirname, "app.mjs");

const term = launch(["node", app], {
  cols: 72,
  rows: 16,
  theme,
  record: path.join(out, `demo-${theme}.mp4`),
  slowMo: 450,
  name: "ship",
});

await expect(term).toHaveText("running");
await term.press("Down");
await term.press("Down");
await term.press("/");
await term.type("api", { delay: 140 });
await term.press("Enter");
await term.getByText("Deploy").click();
await expect(term).toHaveText("shipped api", { timeout: 10000 });
await term.waitForStable(1500, { timeout: 5000 });
await term.screenshot({ path: path.join(out, `poster-${theme}.png`) });
await term.close();
