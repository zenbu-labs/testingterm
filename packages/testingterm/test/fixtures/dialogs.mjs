// Runs each command given as a JSON array of argv arrays, one after the other, and prints how it went.
import { spawnSync } from "node:child_process";

const commands = JSON.parse(process.argv[2]);
commands.forEach((argv, i) => {
  const result = spawnSync(argv[0], argv.slice(1), { encoding: "utf8" });
  const code = result.error ? result.error.code : result.status;
  console.log(`#${i} rc=${code} out=${JSON.stringify(result.stdout ?? "")} err=${JSON.stringify((result.stderr ?? "").trim())}`);
});
console.log("done");
setTimeout(() => {}, 30_000);
