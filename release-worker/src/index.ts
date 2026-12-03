interface R2Object {
  body: ReadableStream;
  httpEtag: string;
  size: number;
  httpMetadata?: { contentType?: string; cacheControl?: string };
}

interface Env {
  RELEASES: { get(key: string): Promise<R2Object | null>; head(key: string): Promise<Omit<R2Object, "body"> | null> };
}

const IMMUTABLE = "public, max-age=31536000, immutable";

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method !== "GET" && request.method !== "HEAD") return new Response(null, { status: 405 });
    const key = decodeURIComponent(new URL(request.url).pathname)
      .replace(/^\/(install\/?)?/, "")
      .replace(/^$/, "v1/stable/install.sh");
    if (key.includes("..")) return new Response("not found\n", { status: 404 });
    const object = request.method === "HEAD" ? await env.RELEASES.head(key) : await env.RELEASES.get(key);
    if (!object) return new Response("not found\n", { status: 404 });
    const headers = new Headers({
      etag: object.httpEtag,
      "content-length": String(object.size),
      "content-type": object.httpMetadata?.contentType ?? "application/octet-stream",
      "cache-control": object.httpMetadata?.cacheControl ?? IMMUTABLE,
      "access-control-allow-origin": "*",
    });
    if (request.headers.get("if-none-match") === object.httpEtag) return new Response(null, { status: 304, headers });
    return new Response("body" in object ? (object as R2Object).body : null, { headers });
  },
};
