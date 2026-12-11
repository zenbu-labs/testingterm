// A stand-in ACP agent for verify(): writes the prompt it gets to $PROMPT_OUT and answers PASS.
import fs from "node:fs";
import readline from "node:readline";

const send = (message) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
for await (const line of readline.createInterface({ input: process.stdin })) {
  const { id, method, params } = JSON.parse(line);
  if (method === "initialize") send({ id, result: { protocolVersion: params.protocolVersion, agentCapabilities: {}, authMethods: [] } });
  else if (method === "session/new") send({ id, result: { sessionId: "fake" } });
  else if (method === "session/prompt") {
    fs.writeFileSync(process.env.PROMPT_OUT, params.prompt[0].text);
    send({ method: "session/update", params: { sessionId: "fake", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "PASS" } } } });
    send({ id, result: { stopReason: "end_turn" } });
  } else if (id !== undefined) send({ id, error: { code: -32601, message: `no ${method}` } });
}
