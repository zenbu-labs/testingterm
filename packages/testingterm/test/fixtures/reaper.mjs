import { spawnSync } from "node:child_process";
console.log("reaping");
const end = Date.now() + 20000;
while (Date.now() < end) spawnSync("/bin/sh", ["-c", "i=0; while [ $i -lt 5000 ]; do i=$((i+1)); done"]);
