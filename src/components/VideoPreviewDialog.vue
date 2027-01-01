<template>
  <dialog
    ref="dialog"
    class="preview-dialog video-dialog"
    aria-labelledby="video-title"
    @cancel.prevent="close"
    @close="$emit('close')"
  >
    <header class="preview-header">
      <h2 id="video-title">{{ entry.name }}</h2>
      <button
        class="button"
        type="button"
        autofocus
        :disabled="busy"
        @click="close"
      >
        閉じる
      </button>
    </header>
    <div class="preview-content video-content">
      <video
        v-if="source && !playbackError"
        :src="source"
        :aria-label="entry.name"
        controls
        playsinline
        preload="metadata"
        @error="showPlaybackError"
      />
      <p v-else role="status">
        {{ playbackError || '動画を読み込んでいます…' }}
      </p>
    </div>
    <form class="preview-toolbar video-rename" @submit.prevent="rename">
      <label for="video-filename">ファイル名</label>
      <input id="video-filename" v-model="name" :disabled="busy" required />
      <span>{{ extension }}</span>
      <button
        class="button primary"
        type="submit"
        :disabled="!canRename || busy || name === originalName"
      >
        {{ busy ? '変更中…' : '名前を変更' }}
      </button>
    </form>
    <p v-if="renameError" class="pdf-page-error" role="alert">
      {{ renameError }}
    </p>
  </dialog>
</template>

<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core';
import { computed, onMounted, onUnmounted, ref } from 'vue';
import type { Entry } from '../search';

const props = defineProps<{
  entry: Entry;
  epoch: number;
  revision: number;
  canRename: boolean;
  renameVideo: (name: string) => Promise<void>;
}>();
defineEmits<{ close: [] }>();
const dialog = ref<HTMLDialogElement | null>(null);
const source = ref('');
const playbackError = ref('');
const renameError = ref('');
const busy = ref(false);
const extension = computed(() =>
  props.entry.name.slice(props.entry.name.lastIndexOf('.')),
);
const originalName = computed(() =>
  props.entry.name.slice(0, -extension.value.length),
);
const name = ref(originalName.value);
let disposed = false;

function release(url: string) {
  return invoke('close_video_preview', { url });
}

onMounted(async () => {
  dialog.value?.showModal();
  try {
    const url = await invoke<string>('open_video_preview', {
      epoch: props.epoch,
      revision: props.revision,
      id: props.entry.id,
    });
    if (disposed) await release(url);
    else source.value = url;
  } catch (failure) {
    if (!disposed)
      playbackError.value = `動画を開けませんでした。 ${String(failure)}`;
  }
});

onUnmounted(() => {
  disposed = true;
  if (source.value) void release(source.value).catch(() => {});
});

function close() {
  if (!busy.value) dialog.value?.close();
}

function showPlaybackError(event: Event) {
  const error = (event.currentTarget as HTMLVideoElement).error;
  playbackError.value =
    error?.code === 3 || error?.code === 4
      ? 'この動画形式またはコーデックは再生できません。'
      : '動画の読み込みが中断されました。';
}

async function rename() {
  if (!props.canRename || busy.value || name.value === originalName.value)
    return;
  renameError.value = '';
  busy.value = true;
  try {
    await props.renameVideo(name.value);
    dialog.value?.close();
  } catch (failure) {
    renameError.value = String(failure);
  } finally {
    busy.value = false;
  }
}
</script>
