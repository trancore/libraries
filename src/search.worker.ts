import {
  SearchIndex,
  type Page,
  type Query,
  type WorkerMessage,
} from './search';

let index = new SearchIndex();
let revision = 0;
let complete = false;
let query: Query | undefined;
let scheduled = 0;

function send() {
  scheduled = 0;
  if (!query || query.revision !== revision) return;
  const entries = index.query(
    query.pattern,
    query.mode,
    query.directory,
    query.sort,
  );
  const page: Page = {
    complete,
    revision,
    request: query.request,
    offset: query.offset,
    total: entries.length,
    entries: entries.slice(query.offset, query.offset + query.limit),
  };
  self.postMessage(page);
}

self.addEventListener('message', ({ data }: MessageEvent<WorkerMessage>) => {
  if (data.type === 'start') {
    revision = data.revision;
    complete = false;
    index = new SearchIndex();
  } else if (data.type === 'batch' && data.revision === revision) {
    index.append(data.entries);
  } else if (data.type === 'query') {
    query = data.query;
  }
  if (data.type === 'end' && data.revision === revision) {
    complete = true;
    self.clearTimeout(scheduled);
    send();
    return;
  }
  if (!scheduled) scheduled = self.setTimeout(send, 20);
});
