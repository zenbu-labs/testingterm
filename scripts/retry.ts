export const RETRY_DELAYS_MS = [10_000, 20_000, 40_000, 60_000, 60_000, 60_000, 60_000];

const TRANSIENT = [
  /TLOG_CREATE_ENTRY_ERROR|CA_CREATE_SIGNING_CERTIFICATE_ERROR/,
  /^npm error .*\(5\d\d\)/m,
  /\bE5\d\d\b/,
  /\bHTTP (5\d\d|429)\b/,
  /\b5\d\d (Internal Server Error|Bad Gateway|Service Unavailable|Gateway Time-?out)\b/i,
  /\b(ECONNRESET|ETIMEDOUT|ECONNREFUSED|EAI_AGAIN|EPIPE|ENETUNREACH|ESOCKETTIMEDOUT|UND_ERR_[A-Z_]+)\b/,
  /socket hang up|connection reset by peer|connection refused|no such host|i\/o timeout|TLS handshake timeout|context deadline exceeded|unexpected EOF/i,
  /: EOF$/m,
];

export class Transient extends Error {}

export interface RetryDeps {
  sleep(ms: number): Promise<void>;
  log(text: string): void;
}

export function isTransientText(text: string): boolean {
  return TRANSIENT.some((pattern) => pattern.test(text));
}

function causeOf(error: unknown): string {
  const cause = (error as Error).cause as { code?: string; message?: string } | undefined;
  return [cause?.code, cause?.message].filter(Boolean).join(": ");
}

function describe(error: unknown): string {
  return error instanceof Error ? `${error.message}\n${causeOf(error)}` : String(error);
}

function reason(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  const cause = causeOf(error);
  return `${error.message.trim()}${cause ? ` (${cause})` : ""}`;
}

export function isTransient(error: unknown): boolean {
  return error instanceof Transient || isTransientText(describe(error));
}

export async function retry<T>(what: string, attempt: () => Promise<T>, deps: RetryDeps): Promise<T> {
  for (let n = 0; ; n++) {
    try {
      return await attempt();
    } catch (error) {
      if (!isTransient(error)) throw error;
      const delay = RETRY_DELAYS_MS[n];
      // fixme: placeholder copy
      if (delay === undefined) throw new Error(`${what} still failed with a transient error after ${n + 1} attempts: ${reason(error)}`);
      // fixme: placeholder copy
      deps.log(`${what}: attempt ${n + 1} of ${RETRY_DELAYS_MS.length + 1} failed with a transient error; retrying in ${delay / 1000}s: ${reason(error)}`);
      await deps.sleep(delay);
    }
  }
}

export const realRetryDeps = (prefix: string, scale = 1): RetryDeps => ({
  sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms * scale)),
  log: (text) => process.stderr.write(`${prefix}: ${text}\n`),
});
