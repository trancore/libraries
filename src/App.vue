<template>
  <main class="app" @click="context = null" @keydown.esc="closeContext">
    <header class="app-header">
      <div class="wordmark">
        <img
          class="brand-icon"
          src="../src-tauri/icons/icon.png"
          width="32"
          height="32"
          alt=""
        />Libraries
      </div>
      <button
        v-if="info.root"
        class="button folder-button"
        type="button"
        :disabled="!ready || choosing || editing || transfer !== null"
        @click="chooseFolder"
      >
        <span class="folder-icon" aria-hidden="true"></span>
        フォルダを変更
      </button>
    </header>

    <section v-if="info.root" class="workspace" aria-label="ファイル検索">
      <div class="workspace-heading">
        <div class="folder-location">
          <h1>{{ breadcrumbs.at(-1)?.name ?? folderName }}</h1>
          <p v-if="!directory" :title="info.root">{{ info.root }}</p>
          <nav
            v-else
            class="breadcrumbs"
            aria-label="フォルダ階層"
            :title="absolutePath(info.root, directory.path)"
          >
            <ol>
              <li>
                <button type="button" @click="navigateDirectory(null, true)">
                  {{ folderName }}
                </button>
              </li>
              <li
                v-for="(crumb, index) in breadcrumbs"
                :key="locationKey(crumb.location)"
              >
                <span aria-hidden="true" class="breadcrumb-separator">/</span>
                <span
                  v-if="index === breadcrumbs.length - 1"
                  aria-current="location"
                  >{{ crumb.name }}</span
                >
                <button
                  v-else
                  type="button"
                  @click="navigateDirectory(crumb.location, true)"
                >
                  {{ crumb.name }}
                </button>
              </li>
            </ol>
          </nav>
        </div>
        <div
          class="connection"
          :class="connection"
          :aria-label="connectionLabel"
        >
          <span class="status-dot" aria-hidden="true"></span
          >{{ connectionLabel }}
        </div>
      </div>
      <div class="search-bar" role="search">
        <div class="search-field">
          <span class="search-icon" aria-hidden="true"></span>
          <input
            v-model="pattern"
            type="search"
            aria-label="ファイルやフォルダを検索"
            :aria-invalid="Boolean(queryError)"
            :aria-describedby="queryError ? 'query-error' : undefined"
            :placeholder="
              mode === 'regex' ? '名前を正規表現で検索' : '名前やパスで検索'
            "
            spellcheck="false"
          />
          <button
            v-if="pattern"
            class="clear-button"
            type="button"
            aria-label="検索欄をクリア"
            @click.prevent="pattern = ''"
          >
            ×
          </button>
        </div>
        <button
          class="button mode-button"
          :class="{ 'mode-active': mode === 'regex' }"
          :aria-pressed="mode === 'regex'"
          type="button"
          @click="mode = mode === 'plain' ? 'regex' : 'plain'"
        >
          <span aria-hidden="true">.*</span> 正規表現
        </button>
      </div>
      <p
        v-if="queryError"
        id="query-error"
        class="message error-text"
        role="alert"
      >
        {{ queryError }}
      </p>
      <p v-if="workspaceError" class="message" role="status">
        <template v-if="connection === 'offline' && info.cachedAt"
          >前回の一覧を表示しています。{{ formattedDate }} 更新。 </template
        >{{ workspaceError }}
      </p>
      <p
        v-if="info.unreadable && connection === 'online'"
        class="message"
        role="status"
      >
        {{ info.unreadable }} 件のサブフォルダを権限不足で読み込めませんでした。
      </p>

      <div class="results-bar">
        <span aria-live="polite">{{ totalLabel }}</span>
        <div class="results-actions">
          <label class="sort-control">
            並び替え
            <select v-model="sort" class="sort-select">
              <option value="name-asc">名前（昇順）</option>
              <option value="name-desc">名前（降順）</option>
              <option value="modified-desc">更新日時（新しい順）</option>
              <option value="modified-asc">更新日時（古い順）</option>
            </select>
          </label>
          <button
            class="text-button refresh"
            type="button"
            :disabled="scanning || choosing || editing || transfer !== null"
            @click="refresh"
          >
            <span
              class="refresh-icon"
              :class="{ spinning: scanning }"
              aria-hidden="true"
              >↻</span
            >
            {{ scanning ? '更新中' : '更新' }}
          </button>
        </div>
      </div>

      <FileGrid
        ref="fileGrid"
        v-model:start="start"
        v-model:page-size="pageSize"
        :page="page"
        :previews="previews"
        :ready="ready"
        :busy="scanning"
        :can-drag="connection === 'online' && !editing"
        :searching="Boolean(pattern)"
        :show-modified="sort === 'modified-asc' || sort === 'modified-desc'"
        :empty-message="emptyMessage"
        @drag="dragFiles(page.revision, $event)"
        @open-directory="navigateDirectory"
        @open-preview="openPreview"
        @context="showContext"
        @dismiss-context="context = null"
      >
        <template #default="{ selectedCount }">
          <footer class="workspace-footer">
            <span v-if="transfer !== null || editing" role="status"
              >ファイルを処理中…</span
            >
            <span v-else-if="selectedCount">{{ selectedCount }} 件を選択</span>
            <span v-else-if="connection === 'online'">{{
              directory
                ? `ファイルをここにドロップして「${folderName}」に移動`
                : 'ファイルをここにドロップして移動'
            }}</span>
          </footer>
        </template>
      </FileGrid>
    </section>

    <section v-else class="start-screen">
      <div v-if="ready" class="start-content">
        <div class="start-art" aria-hidden="true">
          <span class="start-file"></span><span class="start-folder"></span>
        </div>
        <h1>検索フォルダを選択</h1>
        <p>ローカル、NAS、外付けドライブのファイルをまとめて探せます。</p>
        <button
          class="button primary"
          type="button"
          :disabled="choosing"
          @click="chooseFolder"
        >
          <span class="folder-icon" aria-hidden="true"></span>フォルダを選択
        </button>
        <p v-if="workspaceError" role="alert" class="error-text">
          {{ workspaceError }}
        </p>
      </div>
      <p v-else role="status">読み込み中…</p>
    </section>

    <div
      v-if="
        hover &&
        info.root &&
        connection === 'online' &&
        transfer === null &&
        !choosing &&
        !editing
      "
      class="drop-overlay"
      aria-hidden="true"
    >
      <div>
        <span class="folder-icon"></span
        ><strong>「{{ folderName }}」に移動</strong>
      </div>
    </div>

    <div
      v-if="context"
      ref="contextMenu"
      class="context-menu"
      :style="{ left: `${context.x}px`, top: `${context.y}px` }"
      @click.stop
    >
      <button
        v-if="context.entry.kind === 'file'"
        type="button"
        @click="copyFileName"
      >
        ファイル名をコピー
      </button>
      <button type="button" @click="copyParent">
        親フォルダのパスをコピー
      </button>
      <button type="button" :disabled="!canEdit" @click="confirmDelete">
        ゴミ箱に移動…
      </button>
    </div>

    <aside
      v-if="
        transfer === null &&
        (moved || skipped || failures.length || copyMessage || fileMessage)
      "
      class="notice"
      aria-label="操作結果"
    >
      <div>
        <strong role="status">
          <template v-if="fileMessage">{{ fileMessage }}</template>
          <template v-else-if="copyMessage">{{ copyMessage }}</template>
          <template v-else
            >{{ moved }} 件を移動 · {{ skipped }} 件をスキップ<span
              v-if="failures.length"
            >
              · {{ failures.length }} 件の問題</span
            ></template
          >
        </strong>
        <ul v-if="failures.length">
          <li v-for="(failure, index) in failures" :key="index">
            {{ failure }}
          </li>
        </ul>
      </div>
      <button
        class="clear-button"
        aria-label="操作結果を閉じる"
        type="button"
        @click="
          copyMessage = '';
          fileMessage = '';
          dismissResult();
        "
      >
        ×
      </button>
    </aside>

    <FilePreviewDialog
      v-if="previewTarget && !isVideo(previewTarget.entry.name)"
      :entry="previewTarget.entry"
      :revision="previewTarget.revision"
      :online="connection === 'online'"
      :thumbnail="
        page.revision === previewTarget.revision
          ? previews.get(previewTarget.entry.id)
          : undefined
      "
      @close="previewTarget = null"
    />

    <VideoPreviewDialog
      v-if="previewTarget && isVideo(previewTarget.entry.name)"
      :entry="previewTarget.entry"
      :epoch="previewTarget.epoch"
      :revision="previewTarget.revision"
      :can-rename="canEdit && previewTarget.revision === page.revision"
      :rename-video="renameVideo"
      @close="previewTarget = null"
    />

    <dialog
      ref="deleteDialog"
      class="conflict-dialog"
      aria-labelledby="delete-title"
      aria-describedby="delete-description"
      @cancel.prevent="cancelDelete"
    >
      <template v-if="deleteTarget">
        <h2 id="delete-title">
          「{{ deleteTarget.entry.name }}」をゴミ箱に移動しますか？
        </h2>
        <p id="delete-description">
          {{ absolutePath(info.root ?? '', deleteTarget.entry.path) }}
          <br />
          {{
            deleteTarget.entry.kind === 'directory'
              ? 'フォルダは中身ごとゴミ箱に移動します。'
              : 'ゴミ箱からファイルを復元できます。'
          }}
        </p>
        <div class="dialog-actions">
          <button
            class="button"
            type="button"
            autofocus
            :disabled="editing"
            @click="cancelDelete"
          >
            キャンセル
          </button>
          <button
            class="button danger"
            type="button"
            :disabled="!canEdit"
            @click="deleteEntry"
          >
            ゴミ箱に移動
          </button>
        </div>
      </template>
    </dialog>

    <dialog
      ref="collisionDialog"
      class="conflict-dialog"
      aria-labelledby="conflict-title"
      aria-describedby="conflict-description"
      @cancel.prevent="resolveDrop('skip')"
    >
      <template v-if="collision">
        <h2 id="conflict-title">同じ名前のファイルがあります</h2>
        <p id="conflict-description">
          <strong>{{ collision.name }}</strong> をどう処理しますか？
        </p>
        <div class="dialog-actions">
          <button
            class="button"
            type="button"
            autofocus
            @click="resolveDrop('skip')"
          >
            スキップ
          </button>
          <button
            v-if="collision.replace"
            class="button danger"
            type="button"
            @click="resolveDrop('replace')"
          >
            上書き
          </button>
          <button
            class="button primary"
            type="button"
            @click="resolveDrop('rename')"
          >
            別名で移動
          </button>
        </div>
      </template>
    </dialog>
  </main>
</template>

<script setup lang="ts">
import { writeText } from '@tauri-apps/plugin-clipboard-manager';
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import FileGrid from './components/FileGrid.vue';
import FilePreviewDialog from './components/FilePreviewDialog.vue';
import VideoPreviewDialog from './components/VideoPreviewDialog.vue';
import { useLibrary } from './library';
import { isVideo, locationKey, type Entry, type Location } from './search';

const {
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
} = useLibrary();
const {
  queryError,
  pattern,
  mode,
  sort,
  directory,
  openDirectory,
  page,
  start,
  pageSize,
} = search;
const {
  hover,
  transfer,
  collision,
  moved,
  skipped,
  failures,
  dragFiles,
  resolveDrop,
  dismissResult,
} = transfers;

const fileGrid = ref<InstanceType<typeof FileGrid> | null>(null);
type EntryTarget = { entry: Entry; epoch: number; revision: number };
const previewTarget = ref<EntryTarget | null>(null);
const deleteTarget = ref<EntryTarget | null>(null);
const deleteDialog = ref<HTMLDialogElement | null>(null);
const fileMessage = ref('');
const collisionDialog = ref<HTMLDialogElement | null>(null);
const contextMenu = ref<HTMLDivElement | null>(null);
const context = ref<{
  entry: Entry;
  revision: number;
  epoch: number;
  anchor: HTMLElement;
  x: number;
  y: number;
} | null>(null);
const copyMessage = ref('');
let copyTimer = 0;
const folderName = computed(() => {
  const path = info.value.root ?? '';
  const separator = isWindowsPath(path) ? '\\' : '/';
  return path.split(separator).filter(Boolean).at(-1) ?? path;
});
const breadcrumbs = computed(() => {
  if (!directory.value) return [];
  const names = directory.value.path.split('/');
  const keys = locationKey(directory.value).split('/');
  return names.map((name, index) => {
    const path = names.slice(0, index + 1).join('/');
    const key = keys.slice(0, index + 1).join('/');
    return {
      name,
      location: { path, navigationPath: key === path ? undefined : key },
    };
  });
});
const connectionLabel = computed(() => {
  if (connection.value === 'offline') return '接続できません';
  if (connection.value === 'checking') return '接続を確認中';
  return '接続済み';
});
const formattedDate = computed(() =>
  info.value.cachedAt
    ? new Intl.DateTimeFormat('ja', {
        dateStyle: 'short',
        timeStyle: 'short',
      }).format(info.value.cachedAt)
    : '',
);
const totalLabel = computed(
  () => `${new Intl.NumberFormat('ja').format(page.value.total)} 件`,
);
const emptyMessage = computed(() => {
  if (
    scanning.value ||
    (!page.value.revision && connection.value !== 'offline')
  ) {
    return 'ファイルを読み込んでいます…';
  }
  if (connection.value === 'offline' && !info.value.cachedAt)
    return 'フォルダの一覧を読み込めませんでした';
  if (pattern.value) return '検索条件に一致する項目はありません';
  return 'このフォルダは空です';
});
const scrollPositions = new Map<string, number>();
let pendingScroll: number | undefined;

function navigateDirectory(location: Location | null, returning = false) {
  const source = locationKey(directory.value);
  const destination = locationKey(location);
  if (source === destination) return;
  if (!pattern.value) {
    scrollPositions.set(source, fileGrid.value?.scrollPosition() ?? 0);
  }
  pendingScroll = returning ? scrollPositions.get(destination) : undefined;
  fileGrid.value?.reset();
  openDirectory(location);
}

function resetScroll() {
  pendingScroll = undefined;
  start.value = 0;
  fileGrid.value?.reset();
}

watch(pattern, () => {
  if (pattern.value || pendingScroll === undefined) resetScroll();
});
watch(mode, resetScroll);
watch([sort, () => info.value.epoch], () => {
  scrollPositions.clear();
  resetScroll();
});
watch(
  () => info.value.epoch,
  () => {
    previewTarget.value = null;
    cancelDelete();
  },
);
watch(
  page,
  (current) => {
    if (!current.complete || pendingScroll === undefined) return;
    const position = pendingScroll;
    pendingScroll = undefined;
    fileGrid.value?.restoreScroll(position);
  },
  { flush: 'post' },
);
watch(page, (current) => {
  const target = previewTarget.value;
  if (!target || current.revision === target.revision) return;
  const path = locationKey(target.entry);
  const entry = current.entries.find(
    (item) => item.kind === 'file' && locationKey(item) === path,
  );
  if (entry)
    previewTarget.value = { ...target, entry, revision: current.revision };
});
watch(collision, async (current) => {
  await nextTick();
  if (current && !collisionDialog.value?.open)
    collisionDialog.value?.showModal();
  else if (!current && collisionDialog.value?.open)
    collisionDialog.value.close();
});
onUnmounted(() => {
  window.clearTimeout(copyTimer);
});

function openPreview(entry: Entry, revision: number) {
  context.value = null;
  previewTarget.value = { entry, epoch: info.value.epoch, revision };
}

function showContext(event: MouseEvent | KeyboardEvent, entry: Entry) {
  const anchor = event.currentTarget as HTMLElement;
  const bounds = anchor.getBoundingClientRect();
  context.value = {
    entry,
    revision: page.value.revision,
    epoch: info.value.epoch,
    anchor,
    x: event instanceof MouseEvent ? event.clientX : bounds.left,
    y: event instanceof MouseEvent ? event.clientY : bounds.bottom,
  };
  void nextTick(() => {
    const menu = contextMenu.value;
    const current = context.value;
    if (!menu || !current) return;
    current.x = Math.max(
      0,
      Math.min(current.x, window.innerWidth - menu.offsetWidth),
    );
    current.y = Math.max(
      0,
      Math.min(current.y, window.innerHeight - menu.offsetHeight),
    );
    menu
      .querySelector<HTMLButtonElement>('button:not(:disabled)')
      ?.focus({ preventScroll: true });
  });
}

function closeContext() {
  context.value?.anchor.focus({ preventScroll: true });
  context.value = null;
}

function isWindowsPath(path: string) {
  return /^[a-z]:|^\\\\/i.test(path);
}

function absolutePath(root: string, path: string) {
  if (!path) return root;
  const separator = isWindowsPath(root) ? '\\' : '/';
  return `${root.endsWith(separator) ? root : root + separator}${path.replaceAll('/', separator)}`;
}

async function confirmDelete() {
  const target = context.value;
  if (!target || !canEdit.value) return;
  closeContext();
  deleteTarget.value = target;
  await nextTick();
  deleteDialog.value?.showModal();
}

function cancelDelete() {
  if (editing.value) return;
  deleteDialog.value?.close();
  deleteTarget.value = null;
}

async function deleteEntry() {
  const target = deleteTarget.value;
  if (!target || !canEdit.value) return;
  try {
    await editEntry('delete_entry', {
      epoch: target.epoch,
      revision: target.revision,
      id: target.entry.id,
    });
    fileMessage.value = `「${target.entry.name}」をゴミ箱に移動しました。`;
  } catch (failure) {
    fileMessage.value = `ゴミ箱に移動できませんでした。 ${String(failure)}`;
  } finally {
    cancelDelete();
  }
}

async function renameVideo(name: string) {
  const target = previewTarget.value;
  if (!target || target.revision !== page.value.revision) {
    throw new Error('一覧が更新されました。動画を開き直してください。');
  }
  await editEntry(
    'rename_video',
    {
      epoch: target.epoch,
      revision: target.revision,
      id: target.entry.id,
    },
    name,
  );
  fileMessage.value = 'ファイル名を変更しました。';
}

function copyFileName() {
  const entry = context.value?.entry;
  if (!entry) return;
  const dot = entry.name.lastIndexOf('.');
  const name =
    dot > 0 && dot < entry.name.length - 1
      ? entry.name.slice(0, dot)
      : entry.name;
  return copyText(name, 'ファイル名をコピーしました');
}

function copyParent() {
  if (!context.value || !info.value.root) return;
  const root = info.value.root;
  const path = context.value.entry.path;
  const lastSlash = path.lastIndexOf('/');
  const parent = lastSlash < 0 ? '' : path.slice(0, lastSlash);
  return copyText(
    absolutePath(root, parent),
    '親フォルダのパスをコピーしました',
  );
}

async function copyText(text: string, message: string) {
  closeContext();
  try {
    await writeText(text);
    fileMessage.value = '';
    copyMessage.value = message;
    window.clearTimeout(copyTimer);
    copyTimer = window.setTimeout(() => {
      copyMessage.value = '';
    }, 3500);
  } catch (failure) {
    workspaceError.value = String(failure);
  }
}
</script>

<style src="./assets/css/app.scss" lang="scss"></style>
