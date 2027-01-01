import { Channel, invoke } from '@tauri-apps/api/core';
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue';
import { useFileTransfers } from './composables/useFileTransfers';
import { usePreviews } from './composables/usePreviews';
import { useSearch } from './composables/useSearch';
import type { Snapshot } from './search';

interface LibraryInfo {
  root: string | null;
  epoch: number;
  cachedAt: number | null;
  unreadable: number;
}

type Connection = 'checking' | 'online' | 'offline';

export function useLibrary() {
  const info = shallowRef<LibraryInfo>({
    root: null,
    epoch: 0,
    cachedAt: null,
    unreadable: 0,
  });
  const connection = ref<Connection>('checking');
  const ready = ref(false);
  const scanning = ref(false);
  const choosing = ref(false);
  const editing = ref(false);
  const workspaceError = ref('');

  let session = 0;
  let refreshSequence = 0;
  let disposed = false;
  let checkInFlight = false;
  let refreshQueued = false;
  let pollTimer: number;

  const isOnline = computed(() => connection.value === 'online');
  const { revision, updateSnapshot, clearSnapshot, ...search } = useSearch();
  const previews = usePreviews(search.page, revision, isOnline);
  const { listenForDrops, ...transfers } = useFileTransfers(
    isOnline,
    workspaceError,
    (needsRefresh) => {
      if (needsRefresh || refreshQueued) {
        refreshQueued = false;
        void refresh();
      }
    },
  );

  function snapshotChannel(expected: number) {
    return new Channel<Snapshot>((message) => {
      if (disposed || expected !== session) return;
      if (message.type === 'verified') connection.value = 'online';
      else updateSnapshot(message);
    });
  }

  async function refresh() {
    if (!info.value.root || choosing.value || disposed) return;
    if (scanning.value || editing.value || transfers.transfer.value !== null) {
      refreshQueued = true;
      return;
    }
    const expected = session;
    refreshSequence++;
    scanning.value = true;
    workspaceError.value = '';
    try {
      const result = await invoke<LibraryInfo>('refresh_library', {
        epoch: info.value.epoch,
        snapshots: snapshotChannel(expected),
      });
      if (expected !== session || disposed) return;
      info.value = result;
      connection.value = 'online';
    } catch (failure) {
      if (expected !== session || disposed) return;
      connection.value = 'offline';
      workspaceError.value = String(failure);
    } finally {
      if (expected === session && !disposed) {
        scanning.value = false;
        if (refreshQueued) {
          refreshQueued = false;
          void refresh();
        }
      }
    }
  }

  async function chooseFolder() {
    if (choosing.value || editing.value || transfers.transfer.value !== null)
      return;
    choosing.value = true;
    let changed = false;
    try {
      const result = await invoke<LibraryInfo | null>('choose_folder');
      if (!result || disposed) return;
      session++;
      clearSnapshot();
      scanning.value = false;
      info.value = result;
      connection.value = 'checking';
      changed = true;
    } catch (failure) {
      workspaceError.value = String(failure);
    } finally {
      choosing.value = false;
      if (changed) void refresh();
    }
  }

  const canEdit = computed(
    () =>
      isOnline.value &&
      ready.value &&
      !scanning.value &&
      !choosing.value &&
      !editing.value &&
      transfers.transfer.value === null,
  );

  async function editEntry(
    command: 'delete_entry' | 'rename_video',
    target: { epoch: number; revision: number; id: number },
    name?: string,
  ) {
    if (!canEdit.value || target.epoch !== info.value.epoch) {
      throw new Error('一覧を確認してから操作してください。');
    }
    editing.value = true;
    let needsRefresh = false;
    try {
      await invoke(command, {
        ...target,
        name,
        snapshots: snapshotChannel(session),
      });
    } catch (failure) {
      needsRefresh = true;
      throw failure;
    } finally {
      editing.value = false;
      if (needsRefresh || refreshQueued) {
        refreshQueued = false;
        void refresh();
      }
    }
  }

  function focusRefresh() {
    if (ready.value && info.value.root && !scanning.value) void refresh();
  }

  async function poll() {
    if (
      document.visibilityState !== 'visible' ||
      !ready.value ||
      !info.value.root ||
      scanning.value ||
      choosing.value ||
      editing.value ||
      transfers.transfer.value !== null ||
      checkInFlight
    )
      return;
    if (connection.value !== 'online') {
      void refresh();
      return;
    }
    const expected = session;
    const sequence = refreshSequence;
    checkInFlight = true;
    try {
      await invoke('check_folder', { epoch: info.value.epoch });
    } catch (failure) {
      if (session === expected && refreshSequence === sequence && !disposed) {
        connection.value = 'offline';
        workspaceError.value = String(failure);
      }
    } finally {
      checkInFlight = false;
    }
  }

  onMounted(async () => {
    window.addEventListener('focus', focusRefresh);
    pollTimer = window.setInterval(() => void poll(), 15_000);
    try {
      await listenForDrops();
      if (disposed) return;
      const stored = localStorage.getItem('directoryPath');
      const opened = await invoke<LibraryInfo>('open_library', {
        legacy: stored || null,
        snapshots: snapshotChannel(session),
      });
      if (disposed) return;
      info.value = opened;
      if (stored && opened.root) localStorage.removeItem('directoryPath');
      if (info.value.root) void refresh();
    } catch (failure) {
      if (!disposed) workspaceError.value = String(failure);
    } finally {
      ready.value = true;
    }
  });

  onUnmounted(() => {
    disposed = true;
    window.clearInterval(pollTimer);
    window.removeEventListener('focus', focusRefresh);
  });

  return {
    info,
    connection,
    ready,
    scanning,
    choosing,
    editing,
    canEdit,
    editEntry,
    workspaceError,
    search,
    previews,
    transfers,
    refresh,
    chooseFolder,
  };
}
