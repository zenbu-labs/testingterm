// Renders the /og-card page from a running dev server into app/opengraph-image.png (1200x630 at 2x).
// Usage: pnpm dev, then pnpm og [url]. Needs Playwright and Chrome on this machine.
import path from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT ?? "playwright");
const url = process.argv[2] ?? "http://localhost:3000/og-card";
const out = path.resolve(import.meta.dirname, "..", "app", "opengraph-image.png");

const browser = await chromium.launch({ executablePath: process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" });
const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, deviceScaleFactor: 2, colorScheme: "dark" });
await page.goto(url, { waitUntil: "networkidle" });
await page.addStyleTag({ content: "nextjs-portal { display: none !important; }" });
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: out });
await browser.close();
console.log(out);
