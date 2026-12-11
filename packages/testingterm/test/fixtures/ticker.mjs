let tick = 0;
process.stdout.write("\x1b[?25l");
setInterval(() => process.stdout.write(`\rtick ${++tick}`), 4);
