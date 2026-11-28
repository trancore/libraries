<template>
  <main>
    <h1 class="title">📚 Libraries 📚</h1>
    <p class="description">Welcome to Libraries! plaese search text!</p>
    <form class="form">
      <div class="textform-box">
        <label class="label">ディレクトリ：</label>
        <input class="textform" type="text" v-model="directoryPath" />
      </div>
      <div class="textform-box">
        <label class="label">ファイル名：</label>
        <input class="textform" type="text" v-model="searchWord" />
      </div>
      <input class="button" type="button" value="検索" @click="onClickSearch" />
    </form>
    <div class="result-box">
      <p v-if="directoryPath === '' || result === undefined">
        ディレクトリを入力してください
      </p>
      <template v-if="result && result.length > 0">
        <h2>検索結果：</h2>
        <ul v-for="filePath in result">
          <li @click="onClickList(filePath.address)">
            {{ filePath.path }}
          </li>
        </ul>
      </template>
      <p class="error-message" v-if="result?.length === 0">
        指定したファイルは存在しません
      </p>
    </div>
  </main>
</template>

<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core';
import { writeText } from '@tauri-apps/plugin-clipboard-manager';
import { ref, watch } from 'vue';

interface PdfEntry {
  name: string;
  parentPath: string;
}

const directoryPathKey = 'directoryPath';
const directoryPath = ref(localStorage.getItem(directoryPathKey) ?? '');
const searchWord = ref('');
const result = ref<{ address: string; path: string }[]>();
let latestSearch = 0;

watch(directoryPath, (value) => {
  localStorage.setItem(directoryPathKey, value);
});

async function onClickSearch() {
  const search = ++latestSearch;
  const pattern = searchWord.value;

  try {
    const entries = await invoke<PdfEntry[]>('list_pdf_entries', {
      directoryPath: directoryPath.value,
    });
    if (search !== latestSearch) return;

    const regex = entries.length ? new RegExp(pattern) : null;
    const matches = regex
      ? entries.filter(({ name }) => regex.test(name))
      : entries;
    result.value = matches.map(({ name, parentPath }) => ({
      address: parentPath,
      path: `${parentPath}/${name}`,
    }));
  } catch {
    // Keep the previous results when the directory or pattern is invalid.
  }
}

async function onClickList(parentPath: string) {
  await writeText(parentPath);
}
</script>

<style lang="scss">
@use '~/assets/css/reset.scss';

main {
  padding: 12px 24px;
}

.title {
  margin: 12px 0px;
}
.description {
  margin: 24px;
}
.form {
  display: flex;
  flex-direction: column;

  > .textform-box {
    display: flex;
    flex-direction: column;
    margin-bottom: 12px;

    > .label {
      margin-bottom: 8px;
    }
    > .textform {
      padding: 4px;
      width: 80%;
    }
  }
  > .button {
    margin: 24px 0;
    height: 35px;
    width: 200px;
  }
}
.result-box {
  > .error-message {
    color: red;
  }
}
</style>
