// Stdout carries JSON lines only. Everything else goes to stderr.
export function emit(event: Record<string, unknown>): void {
  process.stdout.write(`${JSON.stringify(event)}\n`);
}
