import { onMounted, onUnmounted, ref, shallowRef, watch } from 'vue';
import {
  DEFAULT_SORT,
  locationKey,
  type Entry,
  type Location,
  type Mode,
  type Page,
  type Query,
  type Snapshot,
  type SortOrder,
  type WorkerMessage,
} from '../search';

type SearchSnapshot = Exclude<Snapshot, { type: 'verified' }>;
const INITIAL_PAGE: Page = {
  complete: false,
  revision: 0,
  request: 0,
  offset: 0,
  total: 0,
  entries: [],
};

export function useSearch() {
  const queryError = ref('');
  const pattern = ref('');
  const mode = ref<Mode>('plain');
  const sort = ref<SortOrder>(DEFAULT_SORT);
  const directory = shallowRef<Location | null>(null);
  const page = shallowRef(INITIAL_PAGE);
  const revision = ref(0);
  const start = ref(0);
  const pageSize = ref(24);

  let worker: Worker | undefined;
  let request = 0;
  let disposed = false;
  let queryTimer = 0;
  let regexTimer = 0;
  let timedOutQuery: { revision: number; pattern: string } | undefined;
  let activeQuery: Query | undefined;
  // A worker stopped during a slow regex needs the current snapshot replayed.
  const chunks: Entry[][] = [];
  let snapshotComplete = false;

  function stopRegexTimer() {
    window.clearTimeout(regexTimer);
    regexTimer = 0;
  }

  function stopWorker() {
    worker?.terminate();
    worker = undefined;
  }

  function post(message: WorkerMessage) {
    worker?.postMessage(message);
  }

  function initWorker() {
    const instance = new Worker(
      new URL('../search.worker.ts', import.meta.url),
      {
        type: 'module',
      },
    );
    worker = instance;
    instance.onmessage = ({ data }: MessageEvent<Page>) => {
      if (
        worker !== instance ||
        data.request !== request ||
        data.revision !== revision.value
      )
        return;
      stopRegexTimer();
      page.value = data;
    };
    instance.onerror = () => {
      if (worker !== instance) return;
      stopRegexTimer();
      stopWorker();
      queryError.value =
        '検索を続けられませんでした。検索語を変更してください。';
    };
  }

  function query() {
    if (disposed || !revision.value) return;
    const currentDirectory = locationKey(directory.value);
    if (
      regexTimer &&
      activeQuery &&
      (activeQuery.pattern !== pattern.value ||
        activeQuery.mode !== mode.value ||
        activeQuery.directory !== currentDirectory ||
        activeQuery.revision !== revision.value)
    ) {
      stopRegexTimer();
      stopWorker();
    }
    if (mode.value === 'regex') {
      if (
        timedOutQuery?.revision === revision.value &&
        timedOutQuery.pattern === pattern.value
      )
        return;
      try {
        new RegExp(pattern.value);
      } catch {
        queryError.value = '正規表現が正しくありません。';
        return;
      }
    }
    queryError.value = '';
    if (!worker) {
      initWorker();
      post({ type: 'start', revision: revision.value });
      for (const entries of chunks)
        post({ type: 'batch', revision: revision.value, entries });
      if (snapshotComplete) post({ type: 'end', revision: revision.value });
    }
    const next: Query = {
      request: ++request,
      revision: revision.value,
      mode: mode.value,
      sort: sort.value,
      directory: currentDirectory,
      pattern: pattern.value,
      offset: start.value,
      limit: pageSize.value,
    };
    activeQuery = next;
    post({ type: 'query', query: next });
    watchRegexDuration();
  }

  function watchRegexDuration() {
    const search = activeQuery;
    if (regexTimer || search?.mode !== 'regex' || !search.pattern || !worker)
      return;
    regexTimer = window.setTimeout(() => {
      regexTimer = 0;
      stopWorker();
      timedOutQuery = search;
      queryError.value =
        '正規表現の検索に時間がかかりすぎました。検索語を変更してください。';
    }, 800);
  }

  function updateSnapshot(message: SearchSnapshot) {
    if (message.type === 'start') {
      revision.value = message.revision;
      chunks.length = 0;
      snapshotComplete = false;
      post(message);
      query();
      return;
    }
    if (message.revision !== revision.value) return;
    if (message.type === 'batch') chunks.push(message.entries);
    if (message.type === 'end') snapshotComplete = true;
    post(message);
    if (message.type === 'batch') watchRegexDuration();
  }

  function clearSnapshot() {
    revision.value = 0;
    directory.value = null;
    chunks.length = 0;
    snapshotComplete = false;
    page.value = INITIAL_PAGE;
  }

  function openDirectory(location: Location | null) {
    if (locationKey(location) === locationKey(directory.value)) return;
    directory.value = location;
    pattern.value = '';
    start.value = 0;
    page.value = INITIAL_PAGE;
    query();
  }

  watch([pattern, mode], () => {
    timedOutQuery = undefined;
    window.clearTimeout(queryTimer);
    queryTimer = window.setTimeout(query, 55);
  });
  watch([start, pageSize, sort], query);

  onMounted(initWorker);
  onUnmounted(() => {
    disposed = true;
    window.clearTimeout(queryTimer);
    stopRegexTimer();
    stopWorker();
  });

  return {
    queryError,
    pattern,
    mode,
    sort,
    directory,
    openDirectory,
    page,
    revision,
    start,
    pageSize,
    updateSnapshot,
    clearSnapshot,
  };
}
