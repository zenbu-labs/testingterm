import fs from "node:fs";
import path from "node:path";

import type { Inspectable } from "./ai.ts";
import type { Connection } from "./engine.ts";
import type { InstanceRecord } from "./instances.ts";

export async function attach(record: InstanceRecord, connect: (socket: string) => Promise<Connection>): Promise<Inspectable & { detach(): void }> {
  const connection = await connect(record.socket);
  fs.mkdirSync(record.artifacts, { recursive: true });
  return {
    id: record.id,
    name: record.name,
    command: record.command,
    artifacts: record.artifacts,
    async text() {
      return String((await connection.request("screen")).text ?? "");
    },
    async reports() {
      return (await connection.request<{ reports: unknown[] }>("reports")).reports;
    },
    async screenshot({ name }) {
      const file = path.join(record.artifacts, `${record.id}-${name}-${Date.now()}.png`);
      await connection.request("screenshot", { path: file });
      return { path: file };
    },
    detach() {
      connection.close();
    },
  };
}
