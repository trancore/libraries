import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { onUnmounted, ref, shallowRef, type Ref } from 'vue';

export type DropChoice = 'rename' | 'replace' | 'skip';
type Collision = { type: 'conflict'; name: string; replace: boolean };
type DropOutcome =
  | Collision
  | { type: 'moved' | 'skipped'; name: string }
  | { type: 'copied' | 'failed'; name: string; reason: string }
  | { type: 'end' };

interface DropStep {
  outcome: DropOutcome;
  remaining: number;
}

export function useFileTransfers(
  isOnline: Ref<boolean>,
  workspaceError: Ref<string>,
  onDropFinished: (needsRefresh: boolean) => void,
) {
  const hover = ref(false);
  const transfer = ref<number | null>(null);
  const collision = shallowRef<Collision | null>(null);
  const moved = ref(0);
  const skipped = ref(0);
  const failures = shallowRef<string[]>([]);
  let dragInFlight = false;
  let disposed = false;
  const unlisteners: UnlistenFn[] = [];

  async function dragFiles(revision: number, ids: number[]) {
    if (dragInFlight || !isOnline.value) return;
    dragInFlight = true;
    try {
      await invoke('drag_files', { revision, ids });
    } catch (failure) {
      workspaceError.value = String(failure);
    } finally {
      dragInFlight = false;
    }
  }

  async function handleDrop(id: number, choice?: DropChoice) {
    transfer.value = id;
    collision.value = null;
    try {
      while (!disposed) {
        const { outcome, remaining } = await invoke<DropStep>('next_drop', {
          id,
          choice,
        });
        choice = undefined;
        if (outcome.type === 'conflict') {
          collision.value = outcome;
          return;
        }
        if (outcome.type === 'moved') moved.value++;
        if (outcome.type === 'skipped') skipped.value++;
        if (outcome.type === 'failed' || outcome.type === 'copied') {
          failures.value = [
            ...failures.value,
            outcome.type === 'copied'
              ? `${outcome.name}：コピー済み。元ファイルの削除を完了できませんでした。 ${outcome.reason}`
              : `${outcome.name}：${outcome.reason}`,
          ];
        }
        if (remaining === 0) break;
      }
    } catch (failure) {
      failures.value = [...failures.value, String(failure)];
    } finally {
      if (!collision.value && !disposed) {
        transfer.value = null;
        onDropFinished(moved.value > 0 || failures.value.length > 0);
      }
    }
  }

  function resolveDrop(choice: DropChoice) {
    if (transfer.value !== null) void handleDrop(transfer.value, choice);
  }

  function dismissResult() {
    moved.value = 0;
    skipped.value = 0;
    failures.value = [];
  }

  async function listenForDrops() {
    async function register(listener: Promise<UnlistenFn>) {
      const unlisten = await listener;
      if (disposed) unlisten();
      else unlisteners.push(unlisten);
    }

    await Promise.all([
      register(
        listen<boolean>('library-drop-hover', ({ payload }) => {
          hover.value = payload;
        }),
      ),
      register(
        listen<number>('library-drop', ({ payload }) => {
          if (transfer.value !== null) return;
          dismissResult();
          void handleDrop(payload);
        }),
      ),
    ]);
  }

  onUnmounted(() => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
  });

  return {
    hover,
    transfer,
    collision,
    moved,
    skipped,
    failures,
    dragFiles,
    resolveDrop,
    dismissResult,
    listenForDrops,
  };
}
