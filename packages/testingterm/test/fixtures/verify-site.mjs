import { expect, launch } from "testingterm";

const term = launch("echo hello");
await expect(term).toHaveText("hello");
await term.verify("it says hello", { agent: { command: process.execPath, args: [`${import.meta.dirname}/fake-agent.mjs`] } });
await term.close();
