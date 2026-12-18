// Collects warnings, grouped so a structure with 500 chests prints one line, not 500.
export class Report {
  private counts = new Map<string, number>();
  warn(msg: string) { this.counts.set(msg, (this.counts.get(msg) ?? 0) + 1); }
  get lines(): string[] {
    return [...this.counts].map(([m, n]) => (n > 1 ? `${m} (x${n})` : m));
  }
}
