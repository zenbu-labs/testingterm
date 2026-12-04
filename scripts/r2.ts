import { createHash, createHmac } from "node:crypto";

const sha256 = (data: string | Uint8Array) => createHash("sha256").update(data).digest("hex");
const hmac = (key: string | Buffer, data: string) => createHmac("sha256", key).update(data).digest();

function env(name: string): string {
  const value = process.env[name];
  // fixme: placeholder copy
  if (!value) throw new Error(`${name} is not set; set it in the environment or the workflow`);
  return value;
}

export interface R2Options {
  contentType?: string;
  cacheControl?: string;
}

export async function r2(method: "GET" | "PUT" | "HEAD" | "DELETE", key: string, body?: Uint8Array, options: R2Options = {}): Promise<Response> {
  const account = env("CLOUDFLARE_ACCOUNT_ID");
  const bucket = process.env.R2_BUCKET ?? "testingterm-releases";
  const host = `${account}.r2.cloudflarestorage.com`;
  const path = `/${bucket}/${key.split("/").map(encodeURIComponent).join("/")}`;
  const stamp = new Date().toISOString().replace(/[:-]|\.\d{3}/g, "");
  const day = stamp.slice(0, 8);
  const payload = sha256(body ?? "");
  const signed: Record<string, string> = {
    host,
    "x-amz-content-sha256": payload,
    "x-amz-date": stamp,
    ...(options.contentType && { "content-type": options.contentType }),
    ...(options.cacheControl && { "cache-control": options.cacheControl }),
  };
  const names = Object.keys(signed).sort();
  const canonical = [method, path, "", names.map((name) => `${name}:${signed[name]}`).join("\n") + "\n", names.join(";"), payload].join("\n");
  const scope = `${day}/auto/s3/aws4_request`;
  const key4 = hmac(hmac(hmac(hmac(`AWS4${env("R2_SECRET_ACCESS_KEY")}`, day), "auto"), "s3"), "aws4_request");
  const signature = createHmac("sha256", key4).update(["AWS4-HMAC-SHA256", stamp, scope, sha256(canonical)].join("\n")).digest("hex");
  const { host: _, ...headers } = signed;
  return fetch(`https://${host}${path}`, {
    method,
    body: body as BodyInit | undefined,
    headers: { ...headers, authorization: `AWS4-HMAC-SHA256 Credential=${env("R2_ACCESS_KEY_ID")}/${scope}, SignedHeaders=${names.join(";")}, Signature=${signature}` },
  });
}
