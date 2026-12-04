import fs from "node:fs";
import path from "node:path";
import { launch, expect } from "testingterm";

const app = path.join(import.meta.dirname, "app.mjs");
const out = path.resolve(import.meta.dirname, "../app/components/explainer-frames.json");
const publicDir = path.resolve(import.meta.dirname, "../public");
const frames = {};

for (const theme of ["dark", "light"]) {
  const term = launch(["node", app], { cols: 72, rows: 16, theme });
  const snap = async (name) => {
    const screen = await term.styles();
    frames[name] ??= {};
    frames[name][theme] = screen;
  };
  const t0 = performance.now();
  await expect(term).toHaveText("running");
  await snap("launched");
  await term.press("/");
  await term.waitForGone("press /");
  await snap("slash");
  await term.type("a");
  await term.waitForText("filter  a");
  await snap("a");
  await term.type("p");
  await term.waitForText("filter  ap");
  await snap("ap");
  await term.type("i");
  await term.waitForGone("billing");
  await snap("api");
  await term.press("Enter");
  await term.waitForStable(80);
  await snap("enter");
  const box = await term.getByText("Deploy").box();
  frames.deployBox = box;
  await term.getByText("Deploy").click();
  await term.waitForText("shipping");
  await snap("shipping");
  await expect(term).toHaveText("shipped api");
  await snap("shipped");
  frames.timing ??= {};
  frames.timing[theme] = Math.round(performance.now() - t0);
  await term.close();

  const recorded = launch(["node", app], { cols: 72, rows: 16, theme, slowMo: 380, record: path.join(publicDir, `explainer-${theme}.mp4`) });
  await expect(recorded).toHaveText("running");
  await recorded.press("/");
  await recorded.type("api", { delay: 140 });
  await recorded.press("Enter");
  await recorded.getByText("Deploy").click();
  await expect(recorded).toHaveText("shipped api", { timeout: 10000 });
  await recorded.screenshot({ path: path.join(publicDir, `explainer-${theme}.png`) });
  await recorded.waitForIdle(1200);
  await recorded.close();
}
fs.writeFileSync(out, JSON.stringify(frames));
console.log("wrote", out, frames.timing, frames.deployBox);
