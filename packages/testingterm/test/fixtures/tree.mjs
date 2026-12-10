import { spawn } from "node:child_process";
const child = spawn(process.execPath, ["-e", "console.log('child ' + process.pid); setInterval(() => {}, 1000)"], { stdio: "inherit" });
const stop = () => child.kill();
process.on("SIGHUP", stop);
child.on("exit", () => process.exit(0));
process.stdin.setRawMode(true);
process.stdin.on("data", (key) => key.toString() === "q" && stop());
