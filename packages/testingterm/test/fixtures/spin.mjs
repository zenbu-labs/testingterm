console.log("ready");
process.stdin.once("data", () => {
  const before = process.cpuUsage();
  const used = () => {
    const { user, system } = process.cpuUsage(before);
    return user + system;
  };
  while (used() < Number(process.argv[2]) * 1000) {}
  console.log(`used ${used()}us`);
  if (process.argv[3] === "exit") process.exit(0);
  setTimeout(() => {}, 60000);
});
