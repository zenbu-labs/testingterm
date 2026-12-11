process.stdin.setRawMode(true);
console.log("ready");
let first;
process.stdin.on("data", (data) => {
  first ??= performance.now();
  for (const char of data.toString()) console.log(`key ${char} at ${Math.round(performance.now() - first)}`);
});
