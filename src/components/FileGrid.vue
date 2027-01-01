<template>
  <div
    ref="scroller"
    class="scroller"
    :aria-busy="busy && page.total === 0"
    @scroll.passive="updateRange"
  >
    <div v-if="page.total === 0 && ready" class="empty-results">
      <span class="empty-list-icon" aria-hidden="true"></span>
      <p>{{ emptyMessage }}</p>
    </div>
    <div
      v-else
      class="file-list"
      aria-label="ファイル一覧"
      role="grid"
      :aria-rowcount="Math.ceil(page.total / columns)"
      :aria-colcount="columns"
      :style="{ height: `${Math.ceil(page.total / columns) * ROW_SIZE}px` }"
    >
      <div
        v-for="(row, rowIndex) in rows"
        :key="`${page.revision}-${row[0].id}`"
        class="file-row"
        role="row"
        :aria-rowindex="page.offset / columns + rowIndex + 1"
        :style="{
          top: `${(page.offset / columns + rowIndex) * ROW_SIZE}px`,
          gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
        }"
      >
        <div
          v-for="(entry, column) in row"
          :key="entry.id"
          class="file-cell"
          role="gridcell"
          :aria-colindex="column + 1"
          :aria-selected="selected.has(entry.id)"
        >
          <button
            class="file-card"
            :class="{ selected: selected.has(entry.id) }"
            :tabindex="tabStop === entry.id ? 0 : -1"
            :data-file-id="entry.id"
            :aria-describedby="
              showModified ? `modified-${entry.id}` : undefined
            "
            :aria-label="
              entry.kind === 'directory' ? `フォルダ ${entry.path}` : entry.path
            "
            type="button"
            @focus="focusedId = entry.id"
            @click="select(entry, $event)"
            @dblclick="activate(entry)"
            @keydown="cardKeydown($event, entry, rowIndex, column)"
            @contextmenu.prevent.stop="showContext($event, entry)"
            @pointerdown="trackPointer($event, entry)"
            @pointermove="beginDrag"
            @pointerup="gesture = null"
            @pointercancel="gesture = null"
          >
            <span
              v-if="entry.kind === 'directory'"
              class="file-preview directory-preview"
              aria-hidden="true"
            >
              <span class="folder-icon"></span>
            </span>
            <FileThumbnail
              v-else
              :name="entry.name"
              :preview="previews.get(entry.id)"
            />
            <span class="file-information">
              <span class="file-name" :title="entry.name">{{
                entry.name
              }}</span>
              <span class="file-details">
                <span class="file-path" :title="entry.path">{{
                  entry.kind === 'directory' && !searching
                    ? 'フォルダ'
                    : parentDisplay(entry.path)
                }}</span>
                <span
                  v-if="showModified"
                  :id="`modified-${entry.id}`"
                  class="file-modified"
                  title="更新日時"
                  >{{ formatModified(entry.modifiedAt) }}</span
                >
              </span>
            </span>
          </button>
        </div>
      </div>
    </div>
  </div>
  <slot :selected-count="selected.size"></slot>
</template>

<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import type { Preview } from '../composables/usePreviews';
import type { Entry, Page } from '../search';
import FileThumbnail from './FileThumbnail.vue';

const props = defineProps<{
  page: Page;
  previews: ReadonlyMap<number, Preview>;
  ready: boolean;
  busy: boolean;
  canDrag: boolean;
  searching: boolean;
  showModified: boolean;
  emptyMessage: string;
}>();
const emit = defineEmits<{
  drag: [ids: number[]];
  openDirectory: [entry: Entry];
  openPreview: [entry: Entry, revision: number];
  context: [event: MouseEvent | KeyboardEvent, entry: Entry];
  dismissContext: [];
}>();
const start = defineModel<number>('start', { required: true });
const pageSize = defineModel<number>('pageSize', { required: true });

const ROW_SIZE = 232;
const CARD_WIDTH = 206;
const GAP = 14;
const dateFormat = new Intl.DateTimeFormat('ja', {
  dateStyle: 'short',
  timeStyle: 'short',
});
const scroller = ref<HTMLElement | null>(null);
const columns = ref(1);
const selected = ref(new Map<number, Entry['kind']>());
const focusedId = ref<number | null>(null);
let gesture: { id: number; pointerId: number; x: number; y: number } | null =
  null;
let suppressClick = false;
let pendingFocus = -1;

const rows = computed(() => {
  const rows: Entry[][] = [];
  for (
    let position = 0;
    position < props.page.entries.length;
    position += columns.value
  ) {
    rows.push(props.page.entries.slice(position, position + columns.value));
  }
  return rows;
});
const tabStop = computed(() =>
  props.page.entries.some((entry) => entry.id === focusedId.value)
    ? focusedId.value
    : props.page.entries[0]?.id,
);

const resizer = new ResizeObserver(updateRange);
watch(scroller, (element, previous) => {
  if (previous) resizer.unobserve(previous);
  if (element) {
    resizer.observe(element);
    updateRange();
  }
});
watch(() => props.page.revision, resetSelection);
watch(
  () => props.page,
  () => {
    if (
      pendingFocus !== -1 &&
      pendingFocus >= props.page.offset &&
      pendingFocus < props.page.offset + props.page.entries.length
    )
      void focusResult(pendingFocus);
  },
);
onUnmounted(() => resizer.disconnect());

function scrollPosition() {
  return scroller.value?.scrollTop ?? 0;
}

function restoreScroll(position: number) {
  if (scroller.value) scroller.value.scrollTop = position;
  updateRange();
}

function reset() {
  restoreScroll(0);
  resetSelection();
}
defineExpose({ reset, scrollPosition, restoreScroll });

watch(() => props.page.total, updateRange, { flush: 'post' });

function resetSelection() {
  selected.value = new Map();
  focusedId.value = null;
  emit('dismissContext');
  pendingFocus = -1;
}

function updateRange() {
  const surface = scroller.value;
  if (!surface) return;
  columns.value = Math.max(
    1,
    Math.floor((surface.clientWidth + GAP) / (CARD_WIDTH + GAP)),
  );
  const firstRow = Math.max(0, Math.floor(surface.scrollTop / ROW_SIZE) - 2);
  start.value = firstRow * columns.value;
  pageSize.value =
    (Math.ceil(surface.clientHeight / ROW_SIZE) + 5) * columns.value;
}

function parentDisplay(path: string) {
  const index = path.lastIndexOf('/');
  return index < 0 ? '直下' : path.slice(0, index);
}
function select({ id, kind }: Entry, event: MouseEvent) {
  if (suppressClick) {
    suppressClick = false;
    return;
  }
  focusedId.value = id;
  if (event.metaKey || event.ctrlKey) {
    const next = new Map(selected.value);
    if (!next.delete(id)) next.set(id, kind);
    selected.value = next;
  } else {
    selected.value = new Map([[id, kind]]);
  }
}

function formatModified(modifiedAt: number | null) {
  if (modifiedAt === null) return '—';
  const date = new Date(modifiedAt);
  return Number.isNaN(date.getTime()) ? '—' : dateFormat.format(date);
}

function activate(entry: Entry) {
  if (entry.kind === 'directory') emit('openDirectory', entry);
  else emit('openPreview', entry, props.page.revision);
}

function trackPointer(event: PointerEvent, { id, kind }: Entry) {
  suppressClick = false;
  if (
    kind !== 'file' ||
    event.button !== 0 ||
    event.pointerType === 'touch' ||
    !props.canDrag
  )
    return;
  const card = event.currentTarget as HTMLButtonElement;
  card.setPointerCapture(event.pointerId);
  gesture = {
    id,
    pointerId: event.pointerId,
    x: event.clientX,
    y: event.clientY,
  };
}

function beginDrag(event: PointerEvent) {
  if (
    !gesture ||
    gesture.pointerId !== event.pointerId ||
    (event.buttons & 1) === 0
  )
    return;
  if (Math.hypot(event.clientX - gesture.x, event.clientY - gesture.y) < 6)
    return;
  const card = event.currentTarget as HTMLButtonElement;
  if (card.hasPointerCapture(event.pointerId))
    card.releasePointerCapture(event.pointerId);
  const id = gesture.id;
  gesture = null;
  emit('dismissContext');
  suppressClick = true;
  if (!selected.value.has(id)) selected.value = new Map([[id, 'file']]);
  emit(
    'drag',
    [...selected.value].filter(([, kind]) => kind === 'file').map(([id]) => id),
  );
}

function cardKeydown(
  event: KeyboardEvent,
  entry: Entry,
  row: number,
  col: number,
) {
  const shifts: Record<string, number> = {
    ArrowLeft: -1,
    ArrowRight: 1,
    ArrowUp: -columns.value,
    ArrowDown: columns.value,
  };
  if (event.key in shifts) {
    event.preventDefault();
    const index =
      props.page.offset + row * columns.value + col + shifts[event.key];
    if (index >= 0 && index < props.page.total) void focusResult(index);
  } else if (event.key === 'Enter') {
    event.preventDefault();
    activate(entry);
  } else if (
    event.key === 'ContextMenu' ||
    (event.shiftKey && event.key === 'F10')
  ) {
    event.preventDefault();
    showContext(event, entry);
  }
}

async function focusResult(index: number) {
  const surface = scroller.value;
  if (!surface) return;
  const rowTop = Math.floor(index / columns.value) * ROW_SIZE;
  if (rowTop < surface.scrollTop) surface.scrollTop = rowTop;
  if (rowTop + ROW_SIZE > surface.scrollTop + surface.clientHeight) {
    surface.scrollTop = rowTop + ROW_SIZE - surface.clientHeight;
  }
  const entry = props.page.entries[index - props.page.offset];
  if (!entry) {
    pendingFocus = index;
    updateRange();
    return;
  }
  pendingFocus = -1;
  focusedId.value = entry.id;
  await nextTick();
  surface
    .querySelector<HTMLButtonElement>(`[data-file-id="${entry.id}"]`)
    ?.focus({ preventScroll: true });
}

function showContext(event: MouseEvent | KeyboardEvent, entry: Entry) {
  emit('context', event, entry);
}
</script>
