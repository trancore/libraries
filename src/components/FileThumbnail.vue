<template>
  <span class="file-preview" :class="fileStyle(name)">
    <img
      v-if="preview?.type === 'image'"
      :src="preview.url"
      alt=""
      draggable="false"
    />
    <span
      v-else-if="preview?.type === 'text'"
      class="text-preview"
      aria-hidden="true"
      >{{ preview.text }}</span
    >
    <span v-else class="file-icon" aria-hidden="true"
      ><span>{{ extension(name) }}</span></span
    >
  </span>
</template>

<script setup lang="ts">
import type { Preview } from '../composables/usePreviews';

defineProps<{ name: string; preview?: Preview }>();

function extension(name: string) {
  const index = name.lastIndexOf('.');
  return index > 0
    ? name
        .slice(index + 1)
        .toUpperCase()
        .slice(0, 5)
    : 'FILE';
}
function fileStyle(name: string) {
  if (/\.pdf$/i.test(name)) return 'pdf';
  if (/\.(png|jpe?g|gif|bmp|tiff?|webp)$/i.test(name)) return 'image';
  if (/\.(txt|md|csv|log|json|ya?ml|toml|xml|html?)$/i.test(name))
    return 'text';
  return '';
}
</script>
