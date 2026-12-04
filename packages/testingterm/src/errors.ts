export class EngineError extends Error {
  readonly screen: string | undefined;
  constructor(message: string, screen?: string) {
    super(message);
    this.name = "EngineError";
    this.screen = screen;
  }
}
