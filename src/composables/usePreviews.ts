import { invoke } from '@tauri-apps/api/core';
import { onUnmounted, shallowReactive, watch, type Ref } from 'vue';
import type { Page } from '../search';

export type Preview =
  | { type: 'image'; url: string }
  | { type: 'text'; text: string }
  | { type: 'fallback' };

const PREVIEW_LIMIT = 160;
const PREVIEW_CONCURRENCY = 4;
const FALLBACK: Preview = { type: 'fallback' };
const DECODER = new TextDecoder();
const PREVIEWABLE =
  /\.(?:txt|md|csv|tsv|log|json|ya?ml|toml|ini|xml|html?|css|js|ts|rs|py|sh|sql|vue|rst|c|cpp|h|go|java|pdf|jpe?g|png|gif|bmp|tiff?|webp)$/i;

export function usePreviews(
  page: Ref<Page>,
  revision: Ref<number>,
  isOnline: Ref<boolean>,
) {
  const previews = shallowReactive(new Map<number, Preview>());
  const pending = new Set<string>();
  let disposed = false;

  function canLoad(snapshot: number) {
    return !disposed && isOnline.value && snapshot === revision.value;
  }

  function fill() {
    const snapshot = page.value.revision;
    if (!canLoad(snapshot)) return;
    for (const { id, name, kind } of page.value.entries) {
      if (pending.size >= PREVIEW_CONCURRENCY) break;
      const key = `${snapshot}/${id}`;
      if (
        kind !== 'file' ||
        previews.has(id) ||
        pending.has(key) ||
        !PREVIEWABLE.test(name)
      )
        continue;
      pending.add(key);
      void load(snapshot, id, key);
    }
  }

  async function load(snapshot: number, id: number, key: string) {
    try {
      const bytes = await invoke<ArrayBuffer>('file_preview', {
        revision: snapshot,
        id,
      });
      if (canLoad(snapshot)) remember(id, decodePreview(bytes));
    } catch {
      if (canLoad(snapshot)) remember(id, FALLBACK);
    } finally {
      pending.delete(key);
      fill();
    }
  }

  function remember(id: number, preview: Preview) {
    previews.set(id, preview);
    if (previews.size <= PREVIEW_LIMIT) return;
    const visible = new Set(page.value.entries.map((entry) => entry.id));
    for (const [oldest, item] of previews) {
      if (visible.has(oldest)) continue;
      releasePreview(item);
      previews.delete(oldest);
      break;
    }
  }

  function clear() {
    for (const item of previews.values()) releasePreview(item);
    previews.clear();
  }

  watch(revision, clear, { flush: 'sync' });
  watch([page, isOnline], fill);
  onUnmounted(() => {
    disposed = true;
    clear();
  });

  return previews;
}

function decodePreview(buffer: ArrayBuffer): Preview {
  // The first byte is the payload kind. Rust sends PNG bytes or UTF-8 after it.
  const bytes = new Uint8Array(buffer);
  if (bytes[0] === 1) {
    return {
      type: 'image',
      url: URL.createObjectURL(
        new Blob([buffer.slice(1)], { type: 'image/png' }),
      ),
    };
  }
  if (bytes[0] === 2)
    return { type: 'text', text: DECODER.decode(bytes.subarray(1)) };
  return FALLBACK;
}

function releasePreview(preview: Preview) {
  if (preview.type === 'image') URL.revokeObjectURL(preview.url);
}
