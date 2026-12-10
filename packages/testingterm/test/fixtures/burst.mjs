console.log("ready");
const end = Date.now() + Number(process.argv[2]);
while (Date.now() < end) {}
