export interface Entry {
  id: number;
  name: string;
  path: string;
}

export type Mode = 'plain' | 'regex';

export interface Query {
  revision: number;
  request: number;
  pattern: string;
  mode: Mode;
  offset: number;
  limit: number;
}

export interface Page {
  revision: number;
  request: number;
  offset: number;
  total: number;
  entries: Entry[];
}

export type Snapshot =
  | { type: 'verified' }
  | { type: 'start'; revision: number }
  | { type: 'batch'; revision: number; entries: Entry[] }
  | { type: 'end'; revision: number };

export type WorkerMessage =
  Exclude<Snapshot, { type: 'verified' }> | { type: 'query'; query: Query };

function folded(text: string) {
  return text.normalize('NFC').toLowerCase();
}

export class SearchIndex {
  private ordered: { entry: Entry; foldedPath: string }[] = [];
  private dirty = false;
  private cached?: { pattern: string; mode: Mode; entries: Entry[] };

  append(entries: Entry[]) {
    for (const entry of entries) {
      this.ordered.push({ entry, foldedPath: folded(entry.path) });
    }
    this.dirty = true;
    this.cached = undefined;
  }

  query(pattern: string, mode: Mode) {
    if (this.cached?.pattern === pattern && this.cached.mode === mode) {
      return this.cached.entries;
    }
    if (this.dirty) {
      this.ordered.sort((a, b) => {
        if (a.foldedPath < b.foldedPath) return -1;
        if (a.foldedPath > b.foldedPath) return 1;
        return a.entry.id - b.entry.id;
      });
      this.dirty = false;
    }
    const regex = mode === 'regex' ? new RegExp(pattern) : undefined;
    const needle = folded(pattern);
    const windowsPath = needle.includes('\\')
      ? needle.replaceAll('\\', '/')
      : undefined;
    const entries: Entry[] = [];
    for (const { entry, foldedPath } of this.ordered) {
      if (
        regex
          ? regex.test(entry.name)
          : foldedPath.includes(needle) ||
            (windowsPath !== undefined && foldedPath.includes(windowsPath))
      ) {
        entries.push(entry);
      }
    }
    this.cached = { pattern, mode, entries };
    return entries;
  }
}
