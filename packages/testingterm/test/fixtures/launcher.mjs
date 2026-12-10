import { spawn } from "node:child_process";
const child = spawn(process.execPath, ["-e", "console.log('busy child pid ' + process.pid); const end = Date.now() + 30000; while (Date.now() < end) {}"], { stdio: "inherit" });
const stop = () => {
  child.kill();
  process.exit(0);
};
process.on("SIGHUP", stop);
process.on("SIGTERM", stop);
child.on("exit", () => process.exit(0));
