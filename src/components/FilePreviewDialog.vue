<template>
  <dialog
    ref="dialog"
    class="preview-dialog"
    aria-labelledby="preview-title"
    @close="$emit('close')"
  >
    <header class="preview-header">
      <h2 id="preview-title">{{ entry.name }}</h2>
      <button class="button" type="button" autofocus @click="dialog?.close()">
        閉じる
      </button>
    </header>
    <div v-if="pageCount > 1 || zoomable" class="preview-toolbar">
      <form
        v-if="pageCount > 1"
        class="pdf-navigation"
        aria-label="PDFのページ移動"
        @submit.prevent="jumpToPage"
      >
        <button
          class="button"
          type="button"
          :disabled="page === 1"
          @click="page--"
        >
          前へ
        </button>
        <label class="pdf-page-number">
          ページ
          <input
            ref="pageInput"
            type="number"
            min="1"
            :max="pageCount"
            :value="page"
            required
          />
        </label>
        <span>/ {{ pageCount }}</span>
        <button class="button" type="submit">移動</button>
        <button
          class="button"
          type="button"
          :disabled="page === pageCount"
          @click="page++"
        >
          次へ
        </button>
      </form>
      <div
        v-if="zoomable"
        class="preview-zoom"
        role="group"
        aria-label="表示倍率"
      >
        <button
          class="button"
          type="button"
          aria-label="縮小"
          :disabled="zoom === MIN_ZOOM"
          @click="zoom -= ZOOM_STEP"
        >
          −
        </button>
        <button
          class="button preview-zoom-value"
          type="button"
          :aria-label="`表示倍率 ${zoom}%。100%に戻す`"
          title="100%に戻す"
          @click="zoom = 100"
        >
          {{ zoom }}%
        </button>
        <button
          class="button"
          type="button"
          aria-label="拡大"
          :disabled="zoom === MAX_ZOOM"
          @click="zoom += ZOOM_STEP"
        >
          +
        </button>
      </div>
    </div>
    <div
      class="preview-content"
      :class="{ 'preview-image-content': isPdf || preview?.type === 'image' }"
      :style="{ '--preview-zoom': `${zoom}%` }"
      :tabindex="zoomable ? 0 : undefined"
    >
      <div
        v-if="isPdf || preview?.type === 'image'"
        class="preview-image-stage"
      >
        <img
          v-for="image in previewImages"
          :key="image.url"
          ref="previewImageElements"
          :class="{ 'preview-image-pending': image.pending }"
          :src="image.url"
          :alt="isPdf ? `${entry.name}（${image.page}ページ目）` : entry.name"
          :aria-hidden="image.pending || undefined"
        />
        <p v-if="!preview || preview.type === 'fallback'" role="status">
          {{ previewMessage }}
        </p>
      </div>
      <pre v-else-if="preview?.type === 'text'">{{ preview.text }}</pre>
      <p v-else role="status">{{ previewMessage }}</p>
    </div>
    <p v-if="failedPage" class="pdf-page-error" role="status">
      {{ failedPage }}ページ目を表示できませんでした。
    </p>
  </dialog>
</template>

<script setup lang="ts">
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue';
import {
  canPreview,
  loadPreview,
  releasePreview,
  type Preview,
} from '../composables/usePreviews';
import type { Entry } from '../search';

const props = defineProps<{
  entry: Entry;
  revision: number;
  online: boolean;
  thumbnail?: Preview;
}>();
defineEmits<{ close: [] }>();

const dialog = ref<HTMLDialogElement | null>(null);
const isPdf = computed(() => /\.pdf$/i.test(props.entry.name));
const page = ref(1);
const pageCount = ref(0);
const pageInput = ref<HTMLInputElement | null>(null);
const MIN_ZOOM = 50;
const MAX_ZOOM = 300;
const ZOOM_STEP = 25;
const zoom = ref(100);
type PdfPreview = Extract<Preview, { type: 'pdf' }>;
const expanded = shallowRef<{ page: number; preview: Preview }>();
const pendingPdf = shallowRef<{ page: number; preview: PdfPreview }>();
const previewImageElements = useTemplateRef<HTMLImageElement[]>(
  'previewImageElements',
);
const preview = computed(() => expanded.value?.preview ?? props.thumbnail);
const zoomable = computed(() =>
  Boolean(preview.value && preview.value.type !== 'fallback'),
);
const previewImages = computed(() => {
  const images: { url: string; page: number; pending: boolean }[] = [];
  const current = preview.value;
  if (current?.type === 'pdf' || current?.type === 'image')
    images.push({
      url: current.url,
      page: expanded.value?.page ?? 1,
      pending: false,
    });
  const pending = pendingPdf.value;
  if (pending)
    images.push({
      url: pending.preview.url,
      page: pending.page,
      pending: true,
    });
  return images;
});
const loading = ref(false);
const failedPage = ref<number>();
const previewMessage = computed(() =>
  loading.value
    ? 'プレビューを読み込んでいます…'
    : 'このファイルのプレビューは表示できません。',
);

function jumpToPage() {
  const requestedPage = pageInput.value?.valueAsNumber;
  if (requestedPage === undefined || !Number.isInteger(requestedPage)) return;
  if (requestedPage >= 1 && requestedPage <= pageCount.value)
    page.value = requestedPage;
}

async function decodePdfPage(preview: PdfPreview, page: number) {
  pendingPdf.value = { page, preview };
  await nextTick();
  const image = previewImageElements.value?.find(
    (item) => item.src === preview.url,
  );
  if (!image) return false;
  try {
    await image.decode();
    return true;
  } catch {
    return false;
  }
}

function reportPageFailure(requestedPage: number) {
  if (!expanded.value) return;
  failedPage.value = requestedPage;
  page.value = expanded.value.page;
}

onMounted(() => dialog.value?.showModal());
watch(
  [() => props.online, () => props.revision, page],
  async ([online, revision, requestedPage], _, onCleanup) => {
    if (expanded.value?.page === requestedPage || !canPreview(props.entry.name))
      return;
    if (!online) {
      reportPageFailure(requestedPage);
      return;
    }
    failedPage.value = undefined;
    let cancelled = false;
    onCleanup(() => {
      cancelled = true;
      if (pendingPdf.value) {
        releasePreview(pendingPdf.value.preview);
        pendingPdf.value = undefined;
      }
      loading.value = false;
    });
    loading.value = true;
    const result = await loadPreview(
      revision,
      props.entry.id,
      true,
      requestedPage,
    );
    if (cancelled) {
      releasePreview(result);
      return;
    }
    if (result.type === 'fallback') {
      loading.value = false;
      reportPageFailure(requestedPage);
      return;
    }
    if (result.type === 'pdf') {
      const decoded = await decodePdfPage(result, requestedPage);
      if (cancelled) return;
      pendingPdf.value = undefined;
      if (!decoded) {
        releasePreview(result);
        loading.value = false;
        reportPageFailure(requestedPage);
        return;
      }
      pageCount.value = result.pageCount;
    }
    const previous = expanded.value;
    expanded.value = { page: requestedPage, preview: result };
    loading.value = false;
    if (previous) void nextTick(() => releasePreview(previous.preview));
  },
  { immediate: true },
);
onUnmounted(() => {
  if (expanded.value) releasePreview(expanded.value.preview);
});
</script>
