export interface Entry {
  id: number;
  name: string;
  path: string;
  navigationPath?: string;
  kind: 'file' | 'directory';
  modifiedAt: number | null;
}

export function isVideo(name: string) {
  return /\.(mp4|m4v|mov|webm)$/i.test(name);
}

export type Location = Pick<Entry, 'path' | 'navigationPath'>;

export function locationKey(location: Location | null) {
  return location?.navigationPath ?? location?.path ?? '';
}

export type Mode = 'plain' | 'regex';
export type SortOrder =
  'name-asc' | 'name-desc' | 'modified-asc' | 'modified-desc';
export const DEFAULT_SORT: SortOrder = 'name-asc';

export interface Query {
  revision: number;
  request: number;
  pattern: string;
  mode: Mode;
  sort: SortOrder;
  directory: string;
  offset: number;
  limit: number;
}

export interface Page {
  complete: boolean;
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

const names = new Intl.Collator('ja', { sensitivity: 'base', numeric: true });

function compareNames(a: Entry, b: Entry) {
  return (
    names.compare(a.name, b.name) ||
    names.compare(a.path, b.path) ||
    (a.path < b.path ? -1 : a.path > b.path ? 1 : a.id - b.id)
  );
}

export class SearchIndex {
  private indexed: { entry: Entry; foldedPath: string; parent: string }[] = [];
  private latestVideos = new Map<string, Entry>();
  private cached?: {
    pattern: string;
    mode: Mode;
    directory: string;
    sort: SortOrder;
    entries: Entry[];
  };

  append(entries: Entry[]) {
    for (const entry of entries) {
      const key = locationKey(entry);
      const parent = key.slice(0, Math.max(0, key.lastIndexOf('/')));
      this.indexed.push({ entry, foldedPath: folded(entry.path), parent });
      if (entry.kind === 'file' && isVideo(entry.name)) {
        const current = this.latestVideos.get(parent);
        if (
          !current ||
          (entry.modifiedAt ?? -Infinity) > (current.modifiedAt ?? -Infinity) ||
          (entry.modifiedAt === current.modifiedAt &&
            compareNames(entry, current) < 0)
        ) {
          this.latestVideos.set(parent, entry);
        }
      }
    }
    this.cached = undefined;
  }

  query(
    pattern: string,
    mode: Mode,
    directory = '',
    sort: SortOrder = DEFAULT_SORT,
  ) {
    if (
      this.cached?.pattern === pattern &&
      this.cached.mode === mode &&
      this.cached.directory === directory &&
      this.cached.sort === sort
    ) {
      return this.cached.entries;
    }
    const regex = mode === 'regex' && pattern ? new RegExp(pattern) : undefined;
    const needle = folded(pattern);
    const windowsPath = needle.includes('\\')
      ? needle.replaceAll('\\', '/')
      : undefined;
    const entries: Entry[] = [];
    const subtree = directory ? `${directory}/` : '';
    for (const { entry, foldedPath, parent } of this.indexed) {
      if (
        entry.kind === 'file' &&
        isVideo(entry.name) &&
        this.latestVideos.get(parent) !== entry
      )
        continue;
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
    const direction = sort.endsWith('-desc') ? -1 : 1;
    const byModified = sort === 'modified-asc' || sort === 'modified-desc';
    entries.sort((a, b) => {
      if (a.kind !== b.kind) return a.kind === 'directory' ? -1 : 1;
      if (!byModified) return direction * compareNames(a, b);

      if (a.modifiedAt === b.modifiedAt) return compareNames(a, b);
      if (a.modifiedAt === null) return 1;
      if (b.modifiedAt === null) return -1;
      return direction * (a.modifiedAt - b.modifiedAt);
    });
    this.cached = { pattern, mode, directory, sort, entries };
    return entries;
  }
}
