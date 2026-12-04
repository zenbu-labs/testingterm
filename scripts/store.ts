import fs from "node:fs";
import path from "node:path";

import { r2 } from "./r2.ts";

export interface Store {
  name: string;
  has(key: string): Promise<boolean>;
  get(key: string): Promise<Uint8Array | null>;
  put(key: string, body: Uint8Array, options: { contentType: string; cacheControl: string }): Promise<void>;
}

export function dirStore(dir: string): Store {
  return {
    name: dir,
    async has(key) {
      return fs.existsSync(path.join(dir, key));
    },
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

export function r2Store(): Store {
  return {
    name: `r2://${process.env.R2_BUCKET ?? "testingterm-releases"}`,
    async has(key) {
      return (await r2("HEAD", key)).ok;
    },
    async get(key) {
      const response = await r2("GET", key);
      if (response.status === 404) return null;
      if (!response.ok) throw new Error(`GET ${key}: ${response.status} ${await response.text()}`);
      return new Uint8Array(await response.arrayBuffer());
    },
    async put(key, body, options) {
      const response = await r2("PUT", key, body, options);
      if (!response.ok) throw new Error(`PUT ${key}: ${response.status} ${await response.text()}`);
    },
  };
}
