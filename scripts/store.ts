import fs from "node:fs";
import path from "node:path";

import { r2 } from "./r2.ts";
import { realRetryDeps, retry, Transient, type RetryDeps } from "./retry.ts";

export interface Store {
  name: string;
  get(key: string): Promise<Uint8Array | null>;
  put(key: string, body: Uint8Array, options: { contentType: string; cacheControl: string }): Promise<void>;
}

export function dirStore(dir: string): Store {
  return {
    name: dir,
    async get(key) {
      const file = path.join(dir, key);
      return fs.existsSync(file) ? fs.readFileSync(file) : null;
    },
    async put(key, body) {
      const file = path.join(dir, key);
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(`${file}.part`, body);
      fs.renameSync(`${file}.part`, file);
    },
  };
}

export type Send = typeof r2;

async function failure(method: string, key: string, response: Response): Promise<Error> {
  // fixme: placeholder copy
  const text = `${method} ${key}: ${response.status} ${await response.text()}`;
  return response.status >= 500 || response.status === 429 ? new Transient(text) : new Error(text);
}

export function r2Store(deps: RetryDeps = realRetryDeps("release"), send: Send = r2): Store {
  const request: Send = (method, key, ...rest) =>
    send(method, key, ...rest).catch((error: Error) => {
      // fixme: placeholder copy
      throw new Error(`${method} ${key}: ${error.message}`, { cause: error.cause ?? error });
    });
  return {
    name: `r2://${process.env.R2_BUCKET ?? "testingterm-releases"}`,
    get(key) {
      return retry("R2", async () => {
        const response = await request("GET", key);
        if (response.status === 404) return null;
        if (!response.ok) throw await failure("GET", key, response);
        return new Uint8Array(await response.arrayBuffer());
      }, deps);
    },
    put(key, body, options) {
      return retry("R2", async () => {
        const response = await request("PUT", key, body, options);
        if (!response.ok) throw await failure("PUT", key, response);
      }, deps);
    },
  };
}
