export class Args {
  readonly rest: string[];
  readonly passthrough: string[];

  constructor(argv: string[]) {
    const dash = argv.indexOf("--");
    this.rest = dash === -1 ? [...argv] : argv.slice(0, dash);
    this.passthrough = dash === -1 ? [] : argv.slice(dash + 1);
  }

  flag(...names: string[]): boolean {
    let found = false;
    for (const name of names) {
      let at = this.rest.indexOf(name);
      while (at !== -1) {
        found = true;
        this.rest.splice(at, 1);
        at = this.rest.indexOf(name);
      }
    }
    return found;
  }

  value(...names: string[]): string | undefined {
    for (const name of names) {
      const at = this.rest.indexOf(name);
      if (at === -1) continue;
      const value = this.rest[at + 1];
      // fixme: placeholder copy
      if (value === undefined) throw new UsageError(`${name} needs a value`);
      this.rest.splice(at, 2);
      return value;
    }
    return undefined;
  }

  optional(name: string): string | true | undefined {
    const at = this.rest.indexOf(name);
    if (at === -1) return undefined;
    const value = this.rest[at + 1];
    if (value === undefined || value.startsWith("--")) {
      this.rest.splice(at, 1);
      return true;
    }
    this.rest.splice(at, 2);
    return value;
  }

  values(name: string): string[] {
    const out: string[] = [];
    for (let value = this.value(name); value !== undefined; value = this.value(name)) out.push(value);
    return out;
  }

  number(...names: string[]): number | undefined {
    const raw = this.value(...names);
    if (raw === undefined) return undefined;
    const value = Number(raw);
    // fixme: placeholder copy
    if (!Number.isFinite(value)) throw new UsageError(`${names[0]} needs a number, got ${raw}`);
    return value;
  }

  positional(): string[] {
    const unknown = this.rest.find((arg) => /^--?[a-zA-Z]/.test(arg) && !/^-\d/.test(arg));
    // fixme: placeholder copy
    if (unknown) throw new UsageError(`unknown option ${unknown}`);
    return this.rest;
  }
}

export class UsageError extends Error {}
