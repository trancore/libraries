export interface Entry {
  id: number;
  name: string;
  path: string;
  navigationPath?: string;
  kind: 'file' | 'directory';
}

export type Location = Pick<Entry, 'path' | 'navigationPath'>;

export function locationKey(location: Location | null) {
  return location?.navigationPath ?? location?.path ?? '';
}

export type Mode = 'plain' | 'regex';

export interface Query {
  revision: number;
  request: number;
  pattern: string;
  mode: Mode;
  directory: string;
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
  private ordered: { entry: Entry; foldedPath: string; parent: string }[] = [];
  private dirty = false;
  private cached?: {
    pattern: string;
    mode: Mode;
    directory: string;
    entries: Entry[];
  };

  append(entries: Entry[]) {
    for (const entry of entries) {
      const key = locationKey(entry);
      this.ordered.push({
        entry,
        foldedPath: folded(entry.path),
        parent: key.slice(0, Math.max(0, key.lastIndexOf('/'))),
      });
    }
    this.dirty = true;
    this.cached = undefined;
  }

  query(pattern: string, mode: Mode, directory = '') {
    if (
      this.cached?.pattern === pattern &&
      this.cached.mode === mode &&
      this.cached.directory === directory
    ) {
      return this.cached.entries;
    }
    if (this.dirty) {
      this.ordered.sort((a, b) => {
        if (a.entry.kind !== b.entry.kind)
          return a.entry.kind === 'directory' ? -1 : 1;
        if (a.foldedPath < b.foldedPath) return -1;
        if (a.foldedPath > b.foldedPath) return 1;
        return a.entry.id - b.entry.id;
      });
      this.dirty = false;
    }
    const regex = mode === 'regex' && pattern ? new RegExp(pattern) : undefined;
    const needle = folded(pattern);
    const windowsPath = needle.includes('\\')
      ? needle.replaceAll('\\', '/')
      : undefined;
    const entries: Entry[] = [];
    const subtree = directory ? `${directory}/` : '';
    for (const { entry, foldedPath, parent } of this.ordered) {
      if (!pattern) {
        if (parent === directory) entries.push(entry);
        continue;
      }
      if (subtree && !locationKey(entry).startsWith(subtree)) continue;
      if (
        regex
          ? regex.test(entry.name)
          : foldedPath.includes(needle) ||
            (windowsPath !== undefined && foldedPath.includes(windowsPath))
      ) {
        entries.push(entry);
      }
    }
    this.cached = { pattern, mode, directory, entries };
    return entries;
  }
}
